use std::time::Duration;

pub const ESC_TIMEOUT: Duration = Duration::from_millis(30);
pub const PASTE_TIMEOUT: Duration = Duration::from_millis(500);
pub const KITTY_PUSH: &[u8] = b"\x1b[>1u";
pub const KITTY_POP: &[u8] = b"\x1b[<u";
pub const BRACKETED_PASTE_ON: &[u8] = b"\x1b[?2004h";
pub const BRACKETED_PASTE_OFF: &[u8] = b"\x1b[?2004l";

const MAX_CSI_LEN: usize = 32;
pub const MAX_PASTE_BYTES: usize = 1 << 20;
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
    CtrlL,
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
    PasteDiscard(Vec<u8>),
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
        !matches!(&self.state, ParserState::Ground)
    }

    pub fn pending_timeout(&self) -> Option<Duration> {
        match &self.state {
            ParserState::Ground => None,
            ParserState::Paste(_) | ParserState::PasteDiscard(_) => Some(PASTE_TIMEOUT),
            _ => Some(ESC_TIMEOUT),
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
            ParserState::Csi(_)
            | ParserState::Ss3
            | ParserState::Paste(_)
            | ParserState::Utf8 { .. } => events.push(KeyEvent::Unknown),
            ParserState::PasteDiscard(_) => {}
        }
        events
    }

    fn feed_byte(&mut self, byte: u8, events: &mut Vec<KeyEvent>) {
        if let Some(event) = control_event(byte) {
            if matches!(
                &self.state,
                ParserState::Csi(_)
                    | ParserState::Ss3
                    | ParserState::Paste(_)
                    | ParserState::PasteDiscard(_)
                    | ParserState::Utf8 { .. }
            ) {
                self.state = ParserState::Ground;
                events.push(event);
                return;
            }
        }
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
                } else if buffer.len() >= MAX_PASTE_BYTES {
                    events.push(KeyEvent::Unknown);
                    self.state = ParserState::PasteDiscard(Vec::new());
                } else {
                    self.state = ParserState::Paste(buffer);
                }
            }
            ParserState::PasteDiscard(mut tail) => {
                tail.push(byte);
                if !tail.ends_with(PASTE_END) {
                    if tail.len() > PASTE_END.len() {
                        let excess = tail.len() - PASTE_END.len();
                        tail.drain(..excess);
                    }
                    self.state = ParserState::PasteDiscard(tail);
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
        if let Some(event) = control_event(byte) {
            events.push(event);
            return;
        }
        match byte {
            0x1b => self.state = ParserState::Escape,
            b'\r' => events.push(KeyEvent::Enter),
            b'\n' => events.push(KeyEvent::Newline),
            0x7f | 0x08 => events.push(KeyEvent::Backspace),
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

fn control_event(byte: u8) -> Option<KeyEvent> {
    match byte {
        0x03 => Some(KeyEvent::CtrlC),
        0x04 => Some(KeyEvent::CtrlD),
        0x0c => Some(KeyEvent::CtrlL),
        _ => None,
    }
}

enum CsiAction {
    Event(KeyEvent),
    StartPaste,
}

fn parse_csi(buffer: &[u8]) -> CsiAction {
    if buffer == b"200~" {
        return CsiAction::StartPaste;
    }
    let event = if buffer.starts_with(b"27;") && buffer.ends_with(b"~") {
        parse_modify_other_keys(&buffer[..buffer.len() - 1])
    } else if let Some(params) = buffer.strip_suffix(b"u") {
        parse_csi_u(params)
    } else {
        match buffer {
            b"A" => KeyEvent::Up,
            b"B" => KeyEvent::Down,
            b"C" => KeyEvent::Right,
            b"D" => KeyEvent::Left,
            b"H" | b"1~" | b"7~" => KeyEvent::Home,
            b"F" | b"4~" | b"8~" => KeyEvent::End,
            b"3~" => KeyEvent::Delete,
            _ => KeyEvent::Unknown,
        }
    };
    CsiAction::Event(event)
}

fn parse_csi_u(params: &[u8]) -> KeyEvent {
    let mut fields = params.split(|byte| *byte == b';');
    let Some(code_field) = fields.next() else {
        return KeyEvent::Unknown;
    };
    let Some(modifier) = parse_modifier_field(fields.next()) else {
        return KeyEvent::Unknown;
    };
    if fields.next().is_some() {
        return KeyEvent::Unknown;
    }
    let Some(code) = parse_decimal(code_field) else {
        return KeyEvent::Unknown;
    };
    map_coded_key(code, modifier)
}

fn parse_modify_other_keys(params: &[u8]) -> KeyEvent {
    let mut fields = params.split(|byte| *byte == b';');
    if fields.next() != Some(b"27".as_slice()) {
        return KeyEvent::Unknown;
    }
    let Some(modifier_field) = fields.next() else {
        return KeyEvent::Unknown;
    };
    let Some(modifier) = parse_modifier_field(Some(modifier_field)) else {
        return KeyEvent::Unknown;
    };
    let Some(code_field) = fields.next() else {
        return KeyEvent::Unknown;
    };
    if fields.next().is_some() {
        return KeyEvent::Unknown;
    }
    let Some(code) = parse_decimal(code_field) else {
        return KeyEvent::Unknown;
    };
    map_coded_key(code, modifier)
}

fn parse_modifier_field(field: Option<&[u8]>) -> Option<u32> {
    let Some(field) = field else {
        return Some(1);
    };
    let mut parts = field.split(|byte| *byte == b':');
    let modifier = parse_decimal(parts.next()?)?;
    if modifier == 0 {
        return None;
    }
    if let Some(event_field) = parts.next() {
        let event = parse_decimal(event_field)?;
        if !(1..=3).contains(&event) {
            return None;
        }
    }
    if parts.next().is_some() {
        return None;
    }
    Some(modifier)
}

fn map_coded_key(code: u32, modifier: u32) -> KeyEvent {
    let ctrl = ((modifier - 1) & 4) != 0;
    match code {
        13 if modifier == 1 => KeyEvent::Enter,
        13 if modifier == 2 => KeyEvent::Newline,
        27 if modifier == 1 => KeyEvent::Escape,
        _ if ctrl => match code {
            97 => KeyEvent::Home,
            99 => KeyEvent::CtrlC,
            100 => KeyEvent::CtrlD,
            101 => KeyEvent::End,
            108 => KeyEvent::CtrlL,
            110 => KeyEvent::CtrlN,
            112 => KeyEvent::CtrlP,
            114 => KeyEvent::CtrlR,
            _ => KeyEvent::Unknown,
        },
        _ if modifier == 1 => match char::from_u32(code) {
            Some(character) if !character.is_control() => KeyEvent::Char(character),
            _ => KeyEvent::Unknown,
        },
        _ => KeyEvent::Unknown,
    }
}

fn parse_decimal(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() {
        return None;
    }
    let mut value = 0u32;
    for &byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add(u32::from(byte - b'0'))?;
    }
    Some(value)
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
