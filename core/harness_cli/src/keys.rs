use std::time::Duration;

pub const ESC_TIMEOUT: Duration = Duration::from_millis(30);
pub const KITTY_PUSH: &[u8] = b"\x1b[>1u";
pub const KITTY_POP: &[u8] = b"\x1b[<u";
pub const BRACKETED_PASTE_ON: &[u8] = b"\x1b[?2004h";
pub const BRACKETED_PASTE_OFF: &[u8] = b"\x1b[?2004l";

const MAX_CSI_LEN: usize = 32;
const PASTE_END: &[u8] = b"\x1b[201~";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyEvent {
    Char(char),
    Enter,
    Newline,
    Escape,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    CtrlC,
    CtrlD,
    CtrlN,
    CtrlP,
    CtrlR,
    Paste(String),
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ParserState {
    Ground,
    Escape,
    Csi(Vec<u8>),
    Ss3,
    Paste(Vec<u8>),
    Utf8 { bytes: Vec<u8>, expected: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyDecoder {
    state: ParserState,
}

impl KeyDecoder {
    pub fn new() -> Self {
        Self {
            state: ParserState::Ground,
        }
    }

    pub fn reset(&mut self) {
        self.state = ParserState::Ground;
    }

    pub fn has_pending(&self) -> bool {
        !matches!(self.state, ParserState::Ground | ParserState::Paste(_))
    }

    pub fn pending_timeout(&self) -> Option<Duration> {
        if self.has_pending() {
            Some(ESC_TIMEOUT)
        } else {
            None
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Vec<KeyEvent> {
        let mut events = Vec::new();
        for byte in bytes {
            self.feed_byte(*byte, &mut events);
        }
        events
    }

    pub fn timeout(&mut self) -> Vec<KeyEvent> {
        let mut events = Vec::new();
        match std::mem::replace(&mut self.state, ParserState::Ground) {
            ParserState::Ground => {}
            ParserState::Escape => events.push(KeyEvent::Escape),
            ParserState::Csi(_) | ParserState::Ss3 | ParserState::Utf8 { .. } => {
                events.push(KeyEvent::Unknown)
            }
            ParserState::Paste(buffer) => {
                self.state = ParserState::Paste(buffer);
            }
        }
        events
    }

    fn feed_byte(&mut self, byte: u8, events: &mut Vec<KeyEvent>) {
        let state = std::mem::replace(&mut self.state, ParserState::Ground);
        match state {
            ParserState::Ground => self.ground_byte(byte, events),
            ParserState::Escape => self.escape_byte(byte, events),
            ParserState::Csi(mut buffer) => {
                if (0x40..=0x7e).contains(&byte) {
                    if buffer.len() >= MAX_CSI_LEN {
                        events.push(KeyEvent::Unknown);
                    } else {
                        buffer.push(byte);
                        match parse_csi(&buffer) {
                            CsiAction::Event(event) => events.push(event),
                            CsiAction::StartPaste => self.state = ParserState::Paste(Vec::new()),
                        }
                    }
                } else {
                    if buffer.len() < MAX_CSI_LEN {
                        buffer.push(byte);
                    }
                    self.state = ParserState::Csi(buffer);
                }
            }
            ParserState::Ss3 => {
                let event = match byte {
                    b'A' => KeyEvent::Up,
                    b'B' => KeyEvent::Down,
                    b'C' => KeyEvent::Right,
                    b'D' => KeyEvent::Left,
                    b'H' => KeyEvent::Home,
                    b'F' => KeyEvent::End,
                    _ => KeyEvent::Unknown,
                };
                events.push(event);
            }
            ParserState::Paste(mut buffer) => {
                buffer.push(byte);
                if buffer.ends_with(PASTE_END) {
                    buffer.truncate(buffer.len() - PASTE_END.len());
                    let text = String::from_utf8_lossy(&buffer).into_owned();
                    events.push(KeyEvent::Paste(normalize_newlines(&text)));
                } else {
                    self.state = ParserState::Paste(buffer);
                }
            }
            ParserState::Utf8 {
                mut bytes,
                expected,
            } => {
                if byte & 0xc0 == 0x80 {
                    bytes.push(byte);
                    if bytes.len() == expected {
                        match std::str::from_utf8(&bytes) {
                            Ok(text) if text.chars().count() == 1 => {
                                events.push(KeyEvent::Char(text.chars().next().unwrap_or('\u{fffd}')));
                            }
                            _ => events.push(KeyEvent::Unknown),
                        }
                    } else {
                        self.state = ParserState::Utf8 { bytes, expected };
                    }
                } else {
                    events.push(KeyEvent::Unknown);
                    self.ground_byte(byte, events);
                }
            }
        }
    }

    fn escape_byte(&mut self, byte: u8, events: &mut Vec<KeyEvent>) {
        match byte {
            b'[' => self.state = ParserState::Csi(Vec::new()),
            b'O' => self.state = ParserState::Ss3,
            b'\r' => events.push(KeyEvent::Newline),
            0x1b => {
                events.push(KeyEvent::Escape);
                self.state = ParserState::Escape;
            }
            _ => {
                events.push(KeyEvent::Escape);
                self.ground_byte(byte, events);
            }
        }
    }

    fn ground_byte(&mut self, byte: u8, events: &mut Vec<KeyEvent>) {
        match byte {
            0x1b => self.state = ParserState::Escape,
            b'\r' => events.push(KeyEvent::Enter),
            b'\n' => events.push(KeyEvent::Newline),
            0x7f | 0x08 => events.push(KeyEvent::Backspace),
            0x03 => events.push(KeyEvent::CtrlC),
            0x04 => events.push(KeyEvent::CtrlD),
            0x0e => events.push(KeyEvent::CtrlN),
            0x10 => events.push(KeyEvent::CtrlP),
            0x12 => events.push(KeyEvent::CtrlR),
            0x01 => events.push(KeyEvent::Home),
            0x05 => events.push(KeyEvent::End),
            0x20..=0x7e => events.push(KeyEvent::Char(byte as char)),
            byte if byte >= 0x80 => {
                let expected = utf8_len(byte);
                if expected == 0 {
                    events.push(KeyEvent::Unknown);
                    return;
                }
                let mut bytes = Vec::with_capacity(expected);
                bytes.push(byte);
                self.state = ParserState::Utf8 { bytes, expected };
            }
            _ => events.push(KeyEvent::Unknown),
        }
    }
}

impl Default for KeyDecoder {
    fn default() -> Self {
        Self::new()
    }
}

enum CsiAction {
    Event(KeyEvent),
    StartPaste,
}

fn parse_csi(buffer: &[u8]) -> CsiAction {
    let event = match buffer {
        b"A" => KeyEvent::Up,
        b"B" => KeyEvent::Down,
        b"C" => KeyEvent::Right,
        b"D" => KeyEvent::Left,
        b"H" | b"1~" | b"7~" => KeyEvent::Home,
        b"F" | b"4~" | b"8~" => KeyEvent::End,
        b"3~" => KeyEvent::Delete,
        b"13u" | b"13;1u" => KeyEvent::Enter,
        b"13;2u" => KeyEvent::Newline,
        b"27;2;13~" => KeyEvent::Newline,
        b"27u" => KeyEvent::Escape,
        b"200~" => return CsiAction::StartPaste,
        _ => KeyEvent::Unknown,
    };
    CsiAction::Event(event)
}

fn utf8_len(byte: u8) -> usize {
    match byte {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => 0,
    }
}

pub fn normalize_newlines(input: &str) -> String {
    input.replace("\r\n", "\n").replace('\r', "\n")
}
