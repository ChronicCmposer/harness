use framework_core::CancellationToken;
use framework_session::input::{LineInput, MemoryInput, ReadOutcome, StdinInput, decode_line};

#[test]
fn decode_line_strips_lf_and_crlf_only() {
    assert_eq!(decode_line(b"hello\n"), "hello");
    assert_eq!(decode_line(b"hello\r\n"), "hello");
    assert_eq!(decode_line(b"hello"), "hello");
    assert_eq!(decode_line(b"hello\r"), "hello\r");
    assert_eq!(decode_line(b"\n"), "");
    assert_eq!(decode_line(b"\r\n"), "");
    assert_eq!(decode_line(&[0xff, b'a', b'\n']), "\u{fffd}a");
}

#[test]
fn memory_input_yields_one_line_per_call_then_eof() {
    let token = CancellationToken::new();
    let mut input = MemoryInput::new("one\r\ntwo\nthree");
    assert_eq!(input.read_line(&token, false), ReadOutcome::Line("one".to_owned()));
    assert_eq!(input.read_line(&token, false), ReadOutcome::Line("two".to_owned()));
    assert_eq!(input.read_line(&token, false), ReadOutcome::Line("three".to_owned()));
    assert_eq!(input.read_line(&token, false), ReadOutcome::Eof);
    assert_eq!(input.read_line(&token, false), ReadOutcome::Eof);
}

#[test]
fn memory_input_preserves_empty_lines_and_honors_shutdown() {
    let token = CancellationToken::new();
    let mut input = MemoryInput::new("\n\n");
    assert_eq!(input.read_line(&token, false), ReadOutcome::Line(String::new()));
    assert_eq!(input.read_line(&token, true), ReadOutcome::Line(String::new()));
    token.cancel();
    assert_eq!(input.read_line(&token, false), ReadOutcome::Shutdown);

    let token = CancellationToken::new();
    let mut empty = MemoryInput::new("");
    token.cancel();
    assert_eq!(empty.read_line(&token, false), ReadOutcome::Shutdown);

    let token = CancellationToken::new();
    let mut only_eof = MemoryInput::new("");
    assert_eq!(only_eof.read_line(&token, false), ReadOutcome::Eof);
}

fn pipe_with(data: &[u8]) -> libc::c_int {
    let mut fds = [0; 2];
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    let mut written = 0usize;
    while written < data.len() {
        let result = unsafe {
            libc::write(
                fds[1],
                data[written..].as_ptr().cast(),
                data.len() - written,
            )
        };
        assert!(result > 0);
        written += usize::try_from(result).expect("positive write count");
    }
    assert_eq!(unsafe { libc::close(fds[1]) }, 0);
    fds[0]
}

#[test]
fn stdin_input_reads_non_tty_lines_crlf_and_eof() {
    let fd = pipe_with(b"alpha\r\nbeta\n\ngamma");
    let mut input = StdinInput::with_fd(fd);
    let token = CancellationToken::new();
    assert_eq!(input.read_line(&token, false), ReadOutcome::Line("alpha".to_owned()));
    assert_eq!(input.read_line(&token, false), ReadOutcome::Line("beta".to_owned()));
    assert_eq!(input.read_line(&token, false), ReadOutcome::Line(String::new()));
    assert_eq!(input.read_line(&token, false), ReadOutcome::Line("gamma".to_owned()));
    assert_eq!(input.read_line(&token, false), ReadOutcome::Eof);
    assert_eq!(input.read_line(&token, true), ReadOutcome::Eof);
    assert_eq!(unsafe { libc::close(fd) }, 0);
}

#[test]
fn non_tty_inputs_clear_screen_is_a_noop() {
    let token = CancellationToken::new();
    let mut memory = MemoryInput::new("one\n");
    assert!(memory.clear_screen().is_ok());
    assert_eq!(memory.read_line(&token, false), ReadOutcome::Line("one".to_owned()));

    let fd = pipe_with(b"two\n");
    let mut stdin = StdinInput::with_fd(fd);
    assert!(stdin.clear_screen().is_ok());
    assert_eq!(stdin.read_line(&token, false), ReadOutcome::Line("two".to_owned()));
    assert_eq!(unsafe { libc::close(fd) }, 0);
}

#[test]
fn stdin_input_checks_shutdown_and_reports_errors() {
    let fd = pipe_with(b"ignored\n");
    let token = CancellationToken::new();
    token.cancel();
    let mut input = StdinInput::with_fd(fd);
    assert_eq!(input.read_line(&token, false), ReadOutcome::Shutdown);
    assert_eq!(unsafe { libc::close(fd) }, 0);

    let token = CancellationToken::new();
    let mut invalid = StdinInput::with_fd(-1);
    match invalid.read_line(&token, false) {
        ReadOutcome::Error(message) => assert!(message.contains("stdin"), "{message}"),
        other => panic!("expected error, got {other:?}"),
    }
}
