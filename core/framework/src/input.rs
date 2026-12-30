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
        wake_fd: Option<libc::c_int>,
    ) -> ReadOutcome {
        let _ = (poll, wake_fd);
        self.read_line(shutdown, secret)
    }

    fn clear_screen(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn renders_prompt(&self) -> bool {
        false
    }
}

pub struct WakePipe {
    read_fd: libc::c_int,
    write_fd: libc::c_int,
}

impl WakePipe {
    pub fn new() -> io::Result<Self> {
        let mut fds = [0 as libc::c_int; 2];
        let result = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) };
        if result != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            read_fd: fds[0],
            write_fd: fds[1],
        })
    }

    pub fn read_fd(&self) -> libc::c_int {
        self.read_fd
    }

    pub fn write_fd(&self) -> libc::c_int {
        self.write_fd
    }

    pub fn duplicate_write_fd(&self) -> io::Result<libc::c_int> {
        let fd = unsafe { libc::fcntl(self.write_fd, libc::F_DUPFD_CLOEXEC, 0) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(fd)
    }

    pub fn notify(&self) {
        notify_wake_fd(self.write_fd);
    }

    pub fn drain(&self) {
        drain_wake_fd(self.read_fd);
    }
}

impl Drop for WakePipe {
    fn drop(&mut self) {
        unsafe {
            let _ = libc::close(self.read_fd);
            let _ = libc::close(self.write_fd);
        }
    }
}

pub fn notify_wake_fd(fd: libc::c_int) {
    if fd < 0 {
        return;
    }
    let byte = [1u8; 1];
    let _ = unsafe { libc::write(fd, byte.as_ptr().cast(), 1) };
}

pub fn drain_wake_fd(fd: libc::c_int) {
    if fd < 0 {
        return;
    }
    let mut buffer = [0u8; 64];
    let _ = unsafe { libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len()) };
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
        self.read_plain_with_idle(shutdown, None, None)
    }

    fn read_plain_with_idle(
        &mut self,
        shutdown: &CancellationToken,
        mut poll: Option<&mut dyn FnMut() -> IdlePollResult>,
        wake_fd: Option<libc::c_int>,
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
            let wake_watch = poll.is_some().then_some(wake_fd).flatten();
            let mut descriptors = [
                libc::pollfd {
                    fd: self.fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: wake_watch.unwrap_or(-1),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let count = if wake_watch.is_some() { 2 } else { 1 };
            let timeout_ms = if wake_watch.is_some() { -1 } else { 100 };
            let ready = unsafe { libc::poll(descriptors.as_mut_ptr(), count, timeout_ms) };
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
            if descriptors[0].revents & libc::POLLNVAL != 0 {
                return ReadOutcome::Error("poll stdin: invalid file descriptor".to_owned());
            }
            let stdin_ready = descriptors[0].revents != 0;
            if count == 2 && descriptors[1].revents != 0 {
                drain_wake_fd(descriptors[1].fd);
                if shutdown.is_cancelled() {
                    return ReadOutcome::Shutdown;
                }
                if !stdin_ready {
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
            }
            if !stdin_ready {
                continue;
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
        wake_fd: Option<libc::c_int>,
    ) -> ReadOutcome {
        if secret && self.fd_is_tty() {
            self.read_secret(shutdown)
        } else {
            self.read_plain_with_idle(shutdown, Some(poll), wake_fd)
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
