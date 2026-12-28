use std::io;

use framework_core::CancellationToken;
pub use framework::SyntheticEvent;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadOutcome {
    Line(String),
    Eof,
    Shutdown,
    Error(String),
    ExternalMessage(Box<SyntheticEvent>),
}

pub enum IdlePollResult {
    Continue,
    ExternalMessage(Box<SyntheticEvent>),
    Error(String),
}

pub trait LineInput {
    fn read_line(&mut self, shutdown: &CancellationToken, secret: bool) -> ReadOutcome;

    fn read_line_with_idle(
        &mut self,
        shutdown: &CancellationToken,
        secret: bool,
        poll: &mut dyn FnMut() -> IdlePollResult,
    ) -> ReadOutcome {
        let _ = poll;
        self.read_line(shutdown, secret)
    }

    fn clear_screen(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn renders_prompt(&self) -> bool {
        false
    }
}

pub struct MemoryInput {
    buffer: Vec<u8>,
    position: usize,
}

impl MemoryInput {
    pub fn new(text: &str) -> Self {
        Self {
            buffer: text.as_bytes().to_vec(),
            position: 0,
        }
    }
}

impl LineInput for MemoryInput {
    fn read_line(&mut self, shutdown: &CancellationToken, _secret: bool) -> ReadOutcome {
        if shutdown.is_cancelled() {
            return ReadOutcome::Shutdown;
        }
        if self.position >= self.buffer.len() {
            return ReadOutcome::Eof;
        }
        let rest = &self.buffer[self.position..];
        match rest.iter().position(|byte| *byte == b'\n') {
            Some(offset) => {
                let raw = &rest[..=offset];
                self.position += offset + 1;
                ReadOutcome::Line(decode_line(raw))
            }
            None => {
                let raw = rest;
                self.position = self.buffer.len();
                ReadOutcome::Line(decode_line(raw))
            }
        }
    }
}

pub struct StdinInput {
    fd: libc::c_int,
    buffer: Vec<u8>,
}

impl StdinInput {
    pub fn new() -> Self {
        Self::with_fd(libc::STDIN_FILENO)
    }

    pub fn with_fd(fd: libc::c_int) -> Self {
        Self {
            fd,
            buffer: Vec::new(),
        }
    }

    fn fd_is_tty(&self) -> bool {
        unsafe { libc::isatty(self.fd) == 1 }
    }

    fn read_secret(&mut self, shutdown: &CancellationToken) -> ReadOutcome {
        #[cfg(unix)]
        {
            let mut original = unsafe { std::mem::zeroed::<libc::termios>() };
            if unsafe { libc::tcgetattr(self.fd, &mut original) } == 0 {
                let mut silent = original;
                silent.c_lflag &= !libc::ECHO;
                if unsafe { libc::tcsetattr(self.fd, libc::TCSAFLUSH, &silent) } == 0 {
                    let outcome = self.read_plain(shutdown);
                    unsafe {
                        libc::tcsetattr(self.fd, libc::TCSAFLUSH, &original);
                    }
                    let newline = b"\n";
                    let _ = unsafe { libc::write(2, newline.as_ptr().cast(), 1) };
                    return outcome;
                }
            }
        }
        self.read_plain(shutdown)
    }

    fn read_plain(&mut self, shutdown: &CancellationToken) -> ReadOutcome {
        self.read_plain_with_idle(shutdown, None)
    }

    fn read_plain_with_idle(
        &mut self,
        shutdown: &CancellationToken,
        mut poll: Option<&mut dyn FnMut() -> IdlePollResult>,
    ) -> ReadOutcome {
        loop {
            if let Some(position) = self.buffer.iter().position(|byte| *byte == b'\n') {
                let raw: Vec<u8> = self.buffer.drain(..=position).collect();
                return ReadOutcome::Line(decode_line(&raw));
            }
            if shutdown.is_cancelled() {
                return ReadOutcome::Shutdown;
            }
            if self.fd < 0 {
                return ReadOutcome::Error("read stdin: invalid file descriptor".to_owned());
            }
            let mut descriptor = libc::pollfd {
                fd: self.fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut descriptor, 1, 100) };
            if ready < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return ReadOutcome::Error(format!("poll stdin: {error}"));
            }
            if ready == 0 {
                if let Some(poll) = poll.as_deref_mut() {
                    match poll() {
                        IdlePollResult::Continue => {}
                        IdlePollResult::ExternalMessage(event) => {
                            return ReadOutcome::ExternalMessage(event);
                        }
                        IdlePollResult::Error(message) => return ReadOutcome::Error(message),
                    }
                }
                continue;
            }
            if descriptor.revents & libc::POLLNVAL != 0 {
                return ReadOutcome::Error("poll stdin: invalid file descriptor".to_owned());
            }
            let mut chunk = [0u8; 512];
            let read = unsafe { libc::read(self.fd, chunk.as_mut_ptr().cast(), chunk.len()) };
            if read < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return ReadOutcome::Error(format!("read stdin: {error}"));
            }
            if read == 0 {
                if self.buffer.is_empty() {
                    return ReadOutcome::Eof;
                }
                let raw = std::mem::take(&mut self.buffer);
                return ReadOutcome::Line(decode_line(&raw));
            }
            self.buffer
                .extend_from_slice(&chunk[..usize::try_from(read).unwrap_or(0)]);
        }
    }
}

impl Default for StdinInput {
    fn default() -> Self {
        Self::new()
    }
}

impl LineInput for StdinInput {
    fn read_line(&mut self, shutdown: &CancellationToken, secret: bool) -> ReadOutcome {
        if secret && self.fd_is_tty() {
            self.read_secret(shutdown)
        } else {
            self.read_plain(shutdown)
        }
    }

    fn read_line_with_idle(
        &mut self,
        shutdown: &CancellationToken,
        secret: bool,
        poll: &mut dyn FnMut() -> IdlePollResult,
    ) -> ReadOutcome {
        if secret && self.fd_is_tty() {
            self.read_secret(shutdown)
        } else {
            self.read_plain_with_idle(shutdown, Some(poll))
        }
    }
}

pub fn decode_line(raw: &[u8]) -> String {
    let without_newline = raw.strip_suffix(b"\n").unwrap_or(raw);
    let without_carriage = if without_newline.len() < raw.len() {
        without_newline.strip_suffix(b"\r").unwrap_or(without_newline)
    } else {
        without_newline
    };
    String::from_utf8_lossy(without_carriage).into_owned()
}
