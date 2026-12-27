use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use framework_core::CancellationToken;
use framework_session::render::PromptMode;
use framework_session::theme::{Color, StyleRole, Theme};
use harness_cli_core::editor::{
    Editor, EditorAction, EditorCore, EditorMode, Row, Terminal, Tty, finish_sequence, layout,
    redraw_sequence, write_protocol_enter, write_protocol_leave,
};
use harness_cli_core::input::{LineInput, ReadOutcome};
use harness_cli_core::keys::{
    BRACKETED_PASTE_OFF, BRACKETED_PASTE_ON, ESC_TIMEOUT, KITTY_POP, KITTY_PUSH,
    MAX_PASTE_BYTES, PASTE_TIMEOUT, KeyDecoder, KeyEvent,
};

fn theme(ansi: bool) -> Theme {
    let white = Color {
        r: 255,
        g: 255,
        b: 255,
    };
    Theme::from_colors(white, white, white, white, ansi)
}

fn type_text(core: &mut EditorCore, text: &str) {
    for character in text.chars() {
        assert_eq!(
            core.apply_key(KeyEvent::Char(character)),
            EditorAction::Continue
        );
    }
}

#[test]
fn decoder_decodes_utf8_and_survives_split_boundaries() {
    let mut decoder = KeyDecoder::new();
    assert_eq!(
        decoder.feed("hé🙂".as_bytes()),
        vec![
            KeyEvent::Char('h'),
            KeyEvent::Char('é'),
            KeyEvent::Char('🙂')
        ]
    );
    let mut split = KeyDecoder::new();
    let bytes = "🙂".as_bytes();
    assert!(split.feed(&bytes[..2]).is_empty());
    assert!(split.has_pending());
    assert_eq!(split.pending_timeout(), Some(ESC_TIMEOUT));
    assert_eq!(split.feed(&bytes[2..]), vec![KeyEvent::Char('🙂')]);
    assert!(!split.has_pending());
    assert_eq!(split.pending_timeout(), None);
}

#[test]
fn decoder_timeout_drops_incomplete_utf8_and_sequences_without_hanging() {
    let mut decoder = KeyDecoder::new();
    assert!(decoder.feed(&[0xf0, 0x9f]).is_empty());
    assert!(decoder.has_pending());
    assert_eq!(decoder.timeout(), vec![KeyEvent::Unknown]);
    assert!(!decoder.has_pending());
    assert_eq!(decoder.feed(b"a"), vec![KeyEvent::Char('a')]);

    let mut decoder = KeyDecoder::new();
    assert!(decoder.feed(b"\x1b[").is_empty());
    assert_eq!(decoder.timeout(), vec![KeyEvent::Unknown]);
    assert!(!decoder.has_pending());

    let mut decoder = KeyDecoder::new();
    let mut oversized = b"\x1b[".to_vec();
    oversized.extend(vec![b'1'; 64]);
    let events = decoder.feed(&oversized);
    assert!(events.is_empty());
    assert!(decoder.has_pending());
    assert_eq!(decoder.feed(b"A"), vec![KeyEvent::Unknown]);
    assert!(!decoder.has_pending());
}

#[test]
fn decoder_decodes_navigation_delete_and_control_keys() {
    let mut decoder = KeyDecoder::new();
    assert_eq!(
        decoder.feed(b"\x1b[A\x1b[B\x1b[C\x1b[D"),
        vec![
            KeyEvent::Up,
            KeyEvent::Down,
            KeyEvent::Right,
            KeyEvent::Left
        ]
    );
    assert_eq!(
        decoder.feed(b"\x1b[H\x1b[F\x1b[1~\x1b[4~\x1b[7~\x1b[8~\x1bOH\x1bOF\x1b[3~"),
        vec![
            KeyEvent::Home,
            KeyEvent::End,
            KeyEvent::Home,
            KeyEvent::End,
            KeyEvent::Home,
            KeyEvent::End,
            KeyEvent::Home,
            KeyEvent::End,
            KeyEvent::Delete
        ]
    );
    assert_eq!(
        decoder.feed(b"\x01\x05\x7f\x08\x03\x04"),
        vec![
            KeyEvent::Home,
            KeyEvent::End,
            KeyEvent::Backspace,
            KeyEvent::Backspace,
            KeyEvent::CtrlC,
            KeyEvent::CtrlD
        ]
    );
}

#[test]
fn decoder_maps_enter_newline_and_all_shift_enter_encodings() {
    let mut decoder = KeyDecoder::new();
    assert_eq!(decoder.feed(b"\r"), vec![KeyEvent::Enter]);
    assert_eq!(decoder.feed(b"\x1b[13u"), vec![KeyEvent::Enter]);
    assert_eq!(decoder.feed(b"\n"), vec![KeyEvent::Newline]);
    assert_eq!(decoder.feed(b"\x1b[13;2u"), vec![KeyEvent::Newline]);
    assert_eq!(decoder.feed(b"\x1b[27;2;13~"), vec![KeyEvent::Newline]);
    assert_eq!(decoder.feed(b"\x1b\r"), vec![KeyEvent::Newline]);
}

#[test]
fn decoder_disambiguates_bare_escape_timeout_from_sequences() {
    let mut decoder = KeyDecoder::new();
    assert!(decoder.feed(b"\x1b").is_empty());
    assert!(decoder.has_pending());
    assert_eq!(decoder.pending_timeout(), Some(ESC_TIMEOUT));
    assert_eq!(decoder.timeout(), vec![KeyEvent::Escape]);
    assert!(!decoder.has_pending());

    let mut decoder = KeyDecoder::new();
    assert!(decoder.feed(b"\x1b").is_empty());
    assert_eq!(decoder.feed(b"[A"), vec![KeyEvent::Up]);
    assert!(!decoder.has_pending());

    let mut decoder = KeyDecoder::new();
    assert!(decoder.feed(b"\x1b").is_empty());
    assert_eq!(decoder.feed(b"\r"), vec![KeyEvent::Newline]);
    assert!(!decoder.has_pending());

    let mut decoder = KeyDecoder::new();
    assert_eq!(decoder.feed(b"\x1b[27u"), vec![KeyEvent::Escape]);
    assert_eq!(decoder.feed(b"\x1b[999~"), vec![KeyEvent::Unknown]);
}

#[test]
fn decoder_reads_bracketed_paste_as_literal_multiline_text() {
    let mut decoder = KeyDecoder::new();
    let events = decoder.feed(b"\x1b[200~line1\r\nline2\rline3\x1b[201~");
    assert_eq!(events, vec![KeyEvent::Paste("line1\nline2\nline3".to_owned())]);
    assert!(!decoder.has_pending());

    let mut decoder = KeyDecoder::new();
    assert!(decoder.feed(b"\x1b[200~first\r").is_empty());
    assert_eq!(
        decoder.feed(b"\nsecond\x1b[201~"),
        vec![KeyEvent::Paste("first\nsecond".to_owned())]
    );
    assert_eq!(decoder.feed(b"\r"), vec![KeyEvent::Enter]);
}

#[test]
fn decoder_csi_u_maps_control_and_printable_keys() {
    let mut decoder = KeyDecoder::new();
    assert_eq!(
        decoder.feed(
            b"\x1b[99;5u\x1b[100;5u\x1b[110;5u\x1b[112;5u\x1b[114;5u\x1b[108;5u"
        ),
        vec![
            KeyEvent::CtrlC,
            KeyEvent::CtrlD,
            KeyEvent::CtrlN,
            KeyEvent::CtrlP,
            KeyEvent::CtrlR,
            KeyEvent::CtrlL,
        ]
    );
    assert_eq!(
        decoder.feed(b"\x1b[97;5u\x1b[101;5u\x1b[99;5:1u\x1b[108;5:1u"),
        vec![
            KeyEvent::Home,
            KeyEvent::End,
            KeyEvent::CtrlC,
            KeyEvent::CtrlL,
        ]
    );
    assert_eq!(
        decoder.feed("\x1b[97u\x1b[32u\x1b[233u\x1b[128578u".as_bytes()),
        vec![
            KeyEvent::Char('a'),
            KeyEvent::Char(' '),
            KeyEvent::Char('é'),
            KeyEvent::Char('🙂'),
        ]
    );
    assert_eq!(decoder.feed(b"\x0c"), vec![KeyEvent::CtrlL]);
    assert_eq!(
        decoder.feed(b"\x1b[27;5;99~\x1b[27;5;108~"),
        vec![KeyEvent::CtrlC, KeyEvent::CtrlL]
    );
}

#[test]
fn decoder_rejects_malformed_and_unknown_csi_u_sequences() {
    let malformed: [&[u8]; 10] = [
        b"\x1b[u",
        b"\x1b[;5u",
        b"\x1b[99;u",
        b"\x1b[99;0u",
        b"\x1b[99;5:u",
        b"\x1b[99;5:9u",
        b"\x1b[99;5:1:2u",
        b"\x1b[99;5;1u",
        b"\x1b[9:9;5u",
        b"\x1b[42949672960;5u",
    ];
    for bytes in malformed {
        let mut decoder = KeyDecoder::new();
        assert_eq!(
            decoder.feed(bytes),
            vec![KeyEvent::Unknown],
            "bytes {bytes:?}"
        );
        assert!(!decoder.has_pending(), "bytes {bytes:?}");
    }
    let mut decoder = KeyDecoder::new();
    assert_eq!(decoder.feed(b"\x1b[999~"), vec![KeyEvent::Unknown]);
    assert_eq!(decoder.feed(b"\x1b[13;9u"), vec![KeyEvent::Unknown]);
}

#[test]
fn decoder_emits_control_keys_immediately_mid_sequence() {
    let mut decoder = KeyDecoder::new();
    assert!(decoder.feed(b"\x1b[99;").is_empty());
    assert!(decoder.has_pending());
    assert_eq!(decoder.feed(b"\x03"), vec![KeyEvent::CtrlC]);
    assert!(!decoder.has_pending());
    assert_eq!(decoder.feed(b"a"), vec![KeyEvent::Char('a')]);

    assert!(decoder.feed(b"\x1b[200~unterminated").is_empty());
    assert!(decoder.has_pending());
    assert_eq!(decoder.feed(b"\x04"), vec![KeyEvent::CtrlD]);
    assert!(!decoder.has_pending());

    assert!(decoder.feed(&[0xf0, 0x9f]).is_empty());
    assert!(decoder.has_pending());
    assert_eq!(decoder.feed(b"\x0c"), vec![KeyEvent::CtrlL]);
    assert!(!decoder.has_pending());
    assert_eq!(decoder.feed(b"x"), vec![KeyEvent::Char('x')]);

    assert!(decoder.feed(b"\x1bO").is_empty());
    assert_eq!(decoder.feed(b"\x03"), vec![KeyEvent::CtrlC]);
    assert!(!decoder.has_pending());
}

#[test]
fn decoder_recovers_from_unterminated_and_oversized_bracketed_paste() {
    let mut decoder = KeyDecoder::new();
    assert!(decoder.feed(b"\x1b[200~partial\rtext").is_empty());
    assert!(decoder.has_pending());
    assert_eq!(decoder.pending_timeout(), Some(PASTE_TIMEOUT));
    assert_eq!(decoder.timeout(), vec![KeyEvent::Unknown]);
    assert!(!decoder.has_pending());
    assert_eq!(
        decoder.feed(b"ok"),
        vec![KeyEvent::Char('o'), KeyEvent::Char('k')]
    );

    let mut oversized = b"\x1b[200~".to_vec();
    oversized.extend(vec![b'x'; MAX_PASTE_BYTES + 1]);
    oversized.extend_from_slice(b"\x1b[201~");
    let mut decoder = KeyDecoder::new();
    assert_eq!(decoder.feed(&oversized), vec![KeyEvent::Unknown]);
    assert!(!decoder.has_pending());
    assert_eq!(
        decoder.feed(b"\x1b[200~a\r\nb\x1b[201~"),
        vec![KeyEvent::Paste("a\nb".to_owned())]
    );
    assert_eq!(decoder.feed(b"\r"), vec![KeyEvent::Enter]);
}

#[test]
fn core_inserts_and_moves_across_utf8_boundaries() {
    let mut core = EditorCore::new();
    type_text(&mut core, "aé🙂");
    assert_eq!(core.text(), "aé🙂");
    assert_eq!(core.cursor(), 7);
    assert_eq!(core.apply_key(KeyEvent::Backspace), EditorAction::Continue);
    assert_eq!(core.text(), "aé");
    assert_eq!(core.cursor(), 3);
    assert_eq!(core.apply_key(KeyEvent::Left), EditorAction::Continue);
    assert_eq!(core.cursor(), 1);
    assert_eq!(core.apply_key(KeyEvent::Delete), EditorAction::Continue);
    assert_eq!(core.text(), "a");
    assert_eq!(core.cursor(), 1);
    assert_eq!(core.apply_key(KeyEvent::Right), EditorAction::Continue);
    assert_eq!(core.cursor(), 1);
    assert_eq!(core.apply_key(KeyEvent::Left), EditorAction::Continue);
    assert_eq!(core.cursor(), 0);
    assert_eq!(core.apply_key(KeyEvent::Left), EditorAction::Continue);
    assert_eq!(core.cursor(), 0);
    assert_eq!(core.apply_key(KeyEvent::Backspace), EditorAction::Continue);
    assert_eq!(core.text(), "a");
    assert_eq!(core.apply_key(KeyEvent::Home), EditorAction::Continue);
    assert_eq!(core.cursor(), 0);
    assert_eq!(core.apply_key(KeyEvent::End), EditorAction::Continue);
    assert_eq!(core.cursor(), 1);
    assert_eq!(core.apply_key(KeyEvent::Delete), EditorAction::Continue);
    assert_eq!(core.text(), "a");
}

#[test]
fn core_moves_between_lines_and_columns() {
    let mut core = EditorCore::new();
    type_text(&mut core, "ab\ncde");
    assert_eq!(core.cursor(), 6);
    assert_eq!(core.apply_key(KeyEvent::Up), EditorAction::Continue);
    assert_eq!(core.cursor(), 2);
    assert_eq!(core.apply_key(KeyEvent::Home), EditorAction::Continue);
    assert_eq!(core.cursor(), 0);
    assert_eq!(core.apply_key(KeyEvent::Up), EditorAction::Continue);
    assert_eq!(core.cursor(), 0);
    assert_eq!(core.apply_key(KeyEvent::Down), EditorAction::Continue);
    assert_eq!(core.cursor(), 3);
    assert_eq!(core.apply_key(KeyEvent::Down), EditorAction::Continue);
    assert_eq!(core.cursor(), 3);
    assert_eq!(core.apply_key(KeyEvent::End), EditorAction::Continue);
    assert_eq!(core.cursor(), 6);
    assert_eq!(core.apply_key(KeyEvent::Down), EditorAction::Continue);
    assert_eq!(core.cursor(), 6);
    assert_eq!(core.apply_key(KeyEvent::Home), EditorAction::Continue);
    assert_eq!(core.cursor(), 3);
    assert_eq!(core.apply_key(KeyEvent::End), EditorAction::Continue);
    assert_eq!(core.cursor(), 6);
}

#[test]
fn core_submits_verbatim_multiline_without_trailing_newline() {
    let mut core = EditorCore::new();
    type_text(&mut core, "a");
    assert_eq!(core.apply_key(KeyEvent::Newline), EditorAction::Continue);
    type_text(&mut core, "b");
    assert_eq!(
        core.apply_key(KeyEvent::Enter),
        EditorAction::Submit("a\nb".to_owned())
    );
    assert!(core.is_empty());
    assert_eq!(core.cursor(), 0);
}

#[test]
fn core_ignores_and_clears_blank_or_whitespace_submissions() {
    for blank in ["", "   ", "\n\t\n"] {
        let mut core = EditorCore::new();
        core.insert_str(blank);
        assert_eq!(core.apply_key(KeyEvent::Enter), EditorAction::Continue);
        assert!(core.is_empty(), "blank {blank:?}");
        assert_eq!(core.cursor(), 0);
    }
}

#[test]
fn core_exposes_ctrl_c_ctrl_d_and_paste_actions() {
    let mut core = EditorCore::new();
    assert_eq!(core.apply_key(KeyEvent::CtrlD), EditorAction::Eof);
    assert_eq!(
        core.apply_key(KeyEvent::Paste("x\ny".to_owned())),
        EditorAction::Continue
    );
    assert_eq!(core.text(), "x\ny");
    assert_eq!(core.apply_key(KeyEvent::Left), EditorAction::Continue);
    assert_eq!(core.apply_key(KeyEvent::Left), EditorAction::Continue);
    assert_eq!(core.cursor(), 1);
    assert_eq!(core.apply_key(KeyEvent::CtrlD), EditorAction::Continue);
    assert_eq!(core.text(), "xy");
    assert_eq!(core.apply_key(KeyEvent::CtrlC), EditorAction::Interrupted);
    assert!(core.is_empty());
    assert_eq!(core.mode(), EditorMode::Insert);
    assert_eq!(core.apply_key(KeyEvent::CtrlC), EditorAction::Shutdown);

    let mut other = EditorCore::new();
    assert_eq!(
        other.apply_key(KeyEvent::Paste("p\nq".to_owned())),
        EditorAction::Continue
    );
    assert_eq!(
        other.apply_key(KeyEvent::Enter),
        EditorAction::Submit("p\nq".to_owned())
    );
}

#[test]
fn layout_wraps_with_prompt_and_two_space_continuations() {
    let frame = layout("ab\ncd", 5, 20, PromptMode::Insert);
    assert_eq!(frame.prompt, "[I]> ");
    assert_eq!(
        frame.rows,
        vec![
            Row {
                continuation: false,
                text: "ab".to_owned()
            },
            Row {
                continuation: true,
                text: "cd".to_owned()
            }
        ]
    );
    assert_eq!(frame.render(&theme(false)), "[I]> ab\r\n  cd");
    assert_eq!(frame.cursor_row, 1);
    assert_eq!(frame.cursor_col, 4);

    let wrapped = layout("abcdefghijkl", 12, 10, PromptMode::Insert);
    assert_eq!(
        wrapped.rows,
        vec![
            Row {
                continuation: false,
                text: "abcde".to_owned()
            },
            Row {
                continuation: true,
                text: "fghijkl".to_owned()
            }
        ]
    );
    assert_eq!(wrapped.cursor_row, 1);
    assert_eq!(wrapped.cursor_col, 9);

    let exact = layout("abcdefghijklm", 13, 10, PromptMode::Insert);
    assert_eq!(exact.rows.len(), 3);
    assert_eq!(
        exact.rows[2],
        Row {
            continuation: true,
            text: String::new()
        }
    );
    assert_eq!(exact.cursor_row, 2);
    assert_eq!(exact.cursor_col, 2);
}

#[test]
fn layout_uses_fallback_width_and_prompt_style() {
    let long = "x".repeat(100);
    let frame = layout(&long, 100, 0, PromptMode::Insert);
    assert_eq!(frame.rows.len(), 2);
    assert_eq!(frame.rows[0].text.chars().count(), 75);
    assert_eq!(frame.rows[1].text.chars().count(), 25);

    let ansi = theme(true);
    let styled = layout("hi", 2, 20, PromptMode::Insert);
    assert_eq!(
        styled.render(&ansi),
        format!("{}hi", ansi.style(StyleRole::Prompt, "[I]> "))
    );
}

#[test]
fn redraw_and_finish_sequences_clear_and_position_cursor() {
    let plain = theme(false);
    let frame = layout("abc", 1, 20, PromptMode::Insert);
    assert_eq!(
        redraw_sequence(None, &frame, &plain),
        "[I]> abc\r\x1b[6C"
    );
    assert_eq!(
        redraw_sequence(Some(2), &frame, &plain),
        "\r\x1b[2A\x1b[J[I]> abc\r\x1b[6C"
    );

    let multiline = layout("ab\ncd", 1, 20, PromptMode::Insert);
    assert_eq!(
        redraw_sequence(None, &multiline, &plain),
        "[I]> ab\r\n  cd\x1b[1A\r\x1b[6C"
    );
    assert_eq!(finish_sequence(0, &multiline), "\x1b[1B\r\x1b[4C\r\n");
    assert_eq!(finish_sequence(1, &multiline), "\r\x1b[4C\r\n");
}

#[test]
fn protocol_sequences_push_and_pop_kitty_and_bracketed_paste() {
    let mut output = Vec::new();
    write_protocol_enter(&mut output).expect("protocol enter");
    assert_eq!(
        output,
        [KITTY_PUSH, BRACKETED_PASTE_ON].concat(),
        "unexpected enter bytes"
    );
    let mut output = Vec::new();
    write_protocol_leave(&mut output).expect("protocol leave");
    assert_eq!(
        output,
        [BRACKETED_PASTE_OFF, KITTY_POP].concat(),
        "unexpected leave bytes"
    );
}

enum Step {
    Bytes(Vec<u8>),
    Timeout,
    Cancel(CancellationToken),
    Eof,
    Error(String),
    Panic,
}

struct FakeState {
    entered: usize,
    left: usize,
    output: Vec<u8>,
    input: VecDeque<Step>,
    width: usize,
    poll_timeouts: Vec<i32>,
    enter_fails: bool,
    leave_fails: bool,
}

#[derive(Clone)]
struct FakeTerminal {
    state: Rc<RefCell<FakeState>>,
}

impl FakeTerminal {
    fn new(steps: Vec<Step>, width: usize) -> (Self, Rc<RefCell<FakeState>>) {
        let state = Rc::new(RefCell::new(FakeState {
            entered: 0,
            left: 0,
            output: Vec::new(),
            input: steps.into(),
            width,
            poll_timeouts: Vec::new(),
            enter_fails: false,
            leave_fails: false,
        }));
        (Self { state: state.clone() }, state)
    }
}

impl Terminal for FakeTerminal {
    fn enter(&mut self) -> io::Result<()> {
        let mut state = self.state.borrow_mut();
        if state.enter_fails {
            return Err(io::Error::other("enter failed"));
        }
        state.entered += 1;
        Ok(())
    }

    fn leave(&mut self) -> io::Result<()> {
        let mut state = self.state.borrow_mut();
        state.left += 1;
        if state.leave_fails {
            return Err(io::Error::other("leave failed"));
        }
        Ok(())
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.state.borrow_mut().output.extend_from_slice(bytes);
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn width(&mut self) -> usize {
        self.state.borrow().width
    }

    fn poll(&mut self, timeout_ms: i32) -> io::Result<bool> {
        let mut state = self.state.borrow_mut();
        state.poll_timeouts.push(timeout_ms);
        if matches!(state.input.front(), Some(Step::Timeout)) {
            state.input.pop_front();
            return Ok(false);
        }
        if matches!(state.input.front(), Some(Step::Cancel(_))) {
            let Some(Step::Cancel(token)) = state.input.pop_front() else {
                unreachable!();
            };
            token.cancel();
            return Ok(false);
        }
        Ok(state.input.front().is_some())
    }

    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let step = self.state.borrow_mut().input.pop_front().expect("read step");
        match step {
            Step::Bytes(data) => {
                let count = data.len().min(buf.len());
                buf[..count].copy_from_slice(&data[..count]);
                if count < data.len() {
                    self.state
                        .borrow_mut()
                        .input
                        .push_front(Step::Bytes(data[count..].to_vec()));
                }
                Ok(count)
            }
            Step::Eof => Ok(0),
            Step::Error(message) => Err(io::Error::other(message)),
            Step::Panic => panic!("fake read panic"),
            Step::Timeout | Step::Cancel(_) => Ok(0),
        }
    }
}

fn run_steps(steps: Vec<Step>, width: usize) -> (ReadOutcome, Rc<RefCell<FakeState>>) {
    let (terminal, state) = FakeTerminal::new(steps, width);
    let mut editor = Editor::new(terminal, theme(false));
    let token = CancellationToken::new();
    let outcome = editor.read_line(&token);
    (outcome, state)
}

#[test]
fn editor_submits_line_and_restores_terminal() {
    let (outcome, state) = run_steps(vec![Step::Bytes(b"hi\r".to_vec())], 20);
    assert_eq!(outcome, ReadOutcome::Line("hi".to_owned()));
    let state = state.borrow();
    assert_eq!(state.entered, 1);
    assert_eq!(state.left, 1);
    let output = String::from_utf8_lossy(&state.output).into_owned();
    assert!(output.contains("[I]> "));
    assert!(output.contains("hi"));
    assert!(output.ends_with("\r\n"));
}

#[test]
fn editor_accepts_all_multiline_encodings_and_ctrl_j() {
    let encodings: [&[u8]; 4] = [
        b"a\x1b[13;2ub\r",
        b"a\x1b[27;2;13~b\r",
        b"a\x1b\rb\r",
        b"a\nb\r",
    ];
    for encoding in encodings {
        let (outcome, _) = run_steps(vec![Step::Bytes(encoding.to_vec())], 20);
        assert_eq!(
            outcome,
            ReadOutcome::Line("a\nb".to_owned()),
            "encoding {encoding:?}"
        );
    }
}

#[test]
fn editor_ignores_blank_submissions_and_submits_next_content() {
    let (outcome, _) = run_steps(
        vec![
            Step::Bytes(b"   \r".to_vec()),
            Step::Bytes(b"real\r".to_vec()),
        ],
        20,
    );
    assert_eq!(outcome, ReadOutcome::Line("real".to_owned()));

    let (outcome, _) = run_steps(vec![Step::Bytes(b" \n \r".to_vec()), Step::Eof], 20);
    assert_eq!(outcome, ReadOutcome::Eof);
}

#[test]
fn editor_inserts_bracketed_paste_without_submitting() {
    let (outcome, state) = run_steps(
        vec![Step::Bytes(
            b"\x1b[200~first\r\nsecond\x1b[201~\r".to_vec(),
        )],
        20,
    );
    assert_eq!(
        outcome,
        ReadOutcome::Line("first\nsecond".to_owned())
    );
    assert_eq!(state.borrow().left, 1);
}

#[test]
fn core_ctrl_c_cancels_line_then_exits_and_resets_on_other_keys() {
    let mut core = EditorCore::new();
    type_text(&mut core, "draft");
    assert_eq!(core.apply_key(KeyEvent::CtrlC), EditorAction::Interrupted);
    assert!(core.is_empty());
    assert_eq!(core.cursor(), 0);
    assert_eq!(core.mode(), EditorMode::Insert);
    assert_eq!(core.apply_key(KeyEvent::CtrlC), EditorAction::Shutdown);

    let mut reset = EditorCore::new();
    type_text(&mut reset, "draft");
    assert_eq!(reset.apply_key(KeyEvent::CtrlC), EditorAction::Interrupted);
    assert_eq!(reset.apply_key(KeyEvent::Char('x')), EditorAction::Continue);
    assert_eq!(reset.text(), "x");
    assert_eq!(reset.apply_key(KeyEvent::CtrlC), EditorAction::Interrupted);
    assert!(reset.is_empty());
    assert_eq!(reset.apply_key(KeyEvent::CtrlC), EditorAction::Shutdown);

    let mut submitted = EditorCore::new();
    type_text(&mut submitted, "first");
    assert_eq!(submitted.apply_key(KeyEvent::CtrlC), EditorAction::Interrupted);
    assert_eq!(
        submitted.apply_key(KeyEvent::Enter),
        EditorAction::Continue
    );
    type_text(&mut submitted, "second");
    assert_eq!(submitted.apply_key(KeyEvent::CtrlC), EditorAction::Interrupted);
    assert!(submitted.is_empty());
}

#[test]
fn editor_exposes_ctrl_c_and_ctrl_d_actions() {
    let (outcome, state) = run_steps(vec![Step::Bytes(b"\x03".to_vec()), Step::Eof], 20);
    assert_eq!(outcome, ReadOutcome::Eof);
    assert_eq!(state.borrow().left, 1);

    let (outcome, state) = run_steps(vec![Step::Bytes(b"\x03\x03".to_vec())], 20);
    assert_eq!(outcome, ReadOutcome::Shutdown);
    assert_eq!(state.borrow().left, 1);

    let (outcome, _) = run_steps(
        vec![Step::Bytes(b"draft\x03next\r".to_vec())],
        20,
    );
    assert_eq!(outcome, ReadOutcome::Line("next".to_owned()));

    let (outcome, state) = run_steps(vec![Step::Bytes(b"\x04".to_vec())], 20);
    assert_eq!(outcome, ReadOutcome::Eof);
    assert_eq!(state.borrow().left, 1);

    let (outcome, _) = run_steps(vec![Step::Bytes(b"ab\x1b[D\x04\r".to_vec())], 20);
    assert_eq!(outcome, ReadOutcome::Line("a".to_owned()));
}

#[test]
fn editor_ctrl_l_emits_clear_and_redraws_from_home() {
    let (outcome, state) = run_steps(
        vec![Step::Bytes(b"ab\x1b[13;2ucd\x0cX\r".to_vec())],
        20,
    );
    assert_eq!(outcome, ReadOutcome::Line("ab\ncdX".to_owned()));
    let output = String::from_utf8_lossy(&state.borrow().output).into_owned();
    let clear = "\x1b[2J\x1b[H";
    let mut segments = output.split(clear);
    assert!(segments.next().is_some());
    let after_clear = segments.next().expect("clear sequence emitted");
    assert!(after_clear.starts_with("[I]> ab\r\n  cd"), "{after_clear:?}");
    assert!(!after_clear.starts_with('\r'));
    assert_eq!(state.borrow().left, 1);
}

#[test]
fn editor_handles_escape_timeout_and_split_escape_sequences() {
    let (outcome, state) = run_steps(
        vec![
            Step::Bytes(b"ab".to_vec()),
            Step::Bytes(b"\x1b".to_vec()),
            Step::Timeout,
            Step::Bytes(b"ic\r".to_vec()),
        ],
        20,
    );
    assert_eq!(outcome, ReadOutcome::Line("abc".to_owned()));
    assert!(state.borrow().poll_timeouts.contains(&30));

    let (outcome, _) = run_steps(
        vec![
            Step::Bytes(b"ab".to_vec()),
            Step::Bytes(b"\x1b".to_vec()),
            Step::Bytes(b"[D".to_vec()),
            Step::Bytes(b"X\r".to_vec()),
        ],
        20,
    );
    assert_eq!(outcome, ReadOutcome::Line("aXb".to_owned()));
}

#[test]
fn editor_edits_utf8_and_redraws_with_width_wrapping() {
    let (outcome, state) = run_steps(vec![Step::Bytes("hé🙂\x7f\r".as_bytes().to_vec())], 20);
    assert_eq!(outcome, ReadOutcome::Line("hé".to_owned()));

    let (outcome, state) = run_steps(vec![Step::Bytes(b"abcdefghijkl\r".to_vec())], 10);
    assert_eq!(outcome, ReadOutcome::Line("abcdefghijkl".to_owned()));
    let output = String::from_utf8_lossy(&state.borrow().output).into_owned();
    assert!(output.contains("[I]> abcde\r\n  fghijkl"));
    assert!(output.contains("\x1b[J"));
}

#[test]
fn editor_checks_shutdown_before_enter_and_during_polling() {
    let (terminal, state) = FakeTerminal::new(vec![], 20);
    let mut editor = Editor::new(terminal, theme(false));
    let token = CancellationToken::new();
    token.cancel();
    assert_eq!(editor.read_line(&token), ReadOutcome::Shutdown);
    assert_eq!(state.borrow().entered, 0);
    assert_eq!(state.borrow().left, 0);

    let token = CancellationToken::new();
    let (terminal, state) = FakeTerminal::new(
        vec![
            Step::Cancel(token.clone()),
            Step::Bytes(b"ignored\r".to_vec()),
        ],
        20,
    );
    let mut editor = Editor::new(terminal, theme(false));
    assert_eq!(editor.read_line(&token), ReadOutcome::Shutdown);
    assert_eq!(state.borrow().entered, 1);
    assert_eq!(state.borrow().left, 1);
}

#[test]
fn editor_restores_terminal_on_errors_and_panics() {
    let (terminal, state) = FakeTerminal::new(vec![Step::Error("boom".to_owned())], 20);
    let mut editor = Editor::new(terminal, theme(false));
    let token = CancellationToken::new();
    let outcome = editor.read_line(&token);
    assert!(matches!(outcome, ReadOutcome::Error(message) if message.contains("boom")));
    assert_eq!(state.borrow().entered, 1);
    assert_eq!(state.borrow().left, 1);

    let (terminal, state) = FakeTerminal::new(vec![Step::Eof], 20);
    state.borrow_mut().enter_fails = true;
    let mut editor = Editor::new(terminal, theme(false));
    let outcome = editor.read_line(&token);
    assert!(matches!(outcome, ReadOutcome::Error(message) if message.contains("enter")));
    assert_eq!(state.borrow().entered, 0);
    assert_eq!(state.borrow().left, 0);

    let (terminal, state) = FakeTerminal::new(vec![Step::Bytes(b"hi\r".to_vec())], 20);
    state.borrow_mut().leave_fails = true;
    let mut editor = Editor::new(terminal, theme(false));
    let outcome = editor.read_line(&token);
    assert!(matches!(outcome, ReadOutcome::Error(message) if message.contains("leave")));
    assert_eq!(state.borrow().left, 1);

    let (terminal, state) = FakeTerminal::new(vec![Step::Panic], 20);
    let mut editor = Editor::new(terminal, theme(false));
    let result = catch_unwind(AssertUnwindSafe(|| editor.read_line(&token)));
    assert!(result.is_err());
    assert_eq!(state.borrow().entered, 1);
    assert_eq!(state.borrow().left, 1);
}

#[test]
fn editor_trait_and_tty_fallbacks_work_without_a_tty() {
    let (terminal, state) = FakeTerminal::new(vec![Step::Bytes(b"ok\r".to_vec())], 20);
    let mut editor = Editor::new(terminal, theme(false));
    let token = CancellationToken::new();
    let outcome = LineInput::read_line(&mut editor, &token, false);
    assert_eq!(outcome, ReadOutcome::Line("ok".to_owned()));
    assert_eq!(state.borrow().left, 1);

    let mut tty = Tty::new(-1, Vec::new());
    assert_eq!(tty.width(), 80);
    let token = CancellationToken::new();
    let mut editor = Editor::new(Tty::new(-1, Vec::new()), theme(false));
    let outcome = editor.read_line(&token);
    assert!(matches!(outcome, ReadOutcome::Error(message) if message.contains("enter")));
}

#[test]
fn editor_clear_screen_hook_writes_clear_and_redraws_current_frame() {
    let (terminal, state) = FakeTerminal::new(vec![], 20);
    let mut editor = Editor::new(terminal, theme(false));
    LineInput::clear_screen(&mut editor).expect("clear screen");
    let output = String::from_utf8_lossy(&state.borrow().output).into_owned();
    assert_eq!(output, "\x1b[2J\x1b[H[I]> \r\x1b[5C");
}
