use framework::SyntheticEvent;
use framework_core::CancellationToken;
use framework_session::input::{
    IdlePollResult, LineInput, MemoryInput, ReadOutcome, StdinInput, decode_line,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use serde_json::json;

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

fn open_pipe() -> (libc::c_int, libc::c_int) {
    let mut fds = [0; 2];
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    (fds[0], fds[1])
}

fn synthetic_event(builder: &str, id: &str, text: &str) -> SyntheticEvent {
    SyntheticEvent::new(
        id,
        "scheduler",
        builder,
        text,
        json!({"job_id": "job-1", "outcome": "fired"}),
    )
    .expect("synthetic event")
}

#[test]
fn memory_input_with_idle_keeps_lines_and_does_not_poll() {
    let token = CancellationToken::new();
    let mut input = MemoryInput::new("line\n");
    let mut polls = 0usize;
    let outcome = input.read_line_with_idle(&token, false, &mut || {
        polls += 1;
        IdlePollResult::Continue
    }, None);
    assert_eq!(outcome, ReadOutcome::Line("line".to_owned()));
    assert_eq!(polls, 0);
}

#[test]
fn stdin_idle_poll_delivers_external_message_without_stdin_data() {
    let (read_fd, write_fd) = open_pipe();
    let mut input = StdinInput::with_fd(read_fd);
    let token = CancellationToken::new();
    let event = synthetic_event("job_fired", "evt-1", "job complete");
    let mut polls = 0usize;
    let outcome = input.read_line_with_idle(&token, false, &mut || {
        polls += 1;
        IdlePollResult::ExternalMessage(Box::new(event.clone()))
    }, None);
    match outcome {
        ReadOutcome::ExternalMessage(delivered) => {
            assert_eq!(delivered.id(), "evt-1");
            assert_eq!(delivered.source(), "scheduler");
            assert_eq!(delivered.kind(), "job_fired");
            assert_eq!(delivered.text(), "job complete");
            assert!(delivered.metadata_json().contains("job-1"));
        }
        other => panic!("expected external message, got {other:?}"),
    }
    assert!(polls >= 1);
    assert_eq!(unsafe { libc::close(read_fd) }, 0);
    assert_eq!(unsafe { libc::close(write_fd) }, 0);
}

#[test]
fn stdin_idle_poll_reports_host_errors() {
    let (read_fd, write_fd) = open_pipe();
    let mut input = StdinInput::with_fd(read_fd);
    let token = CancellationToken::new();
    let outcome = input.read_line_with_idle(&token, false, &mut || {
        IdlePollResult::Error("host source failed".to_owned())
    }, None);
    assert_eq!(outcome, ReadOutcome::Error("host source failed".to_owned()));
    assert_eq!(unsafe { libc::close(read_fd) }, 0);
    assert_eq!(unsafe { libc::close(write_fd) }, 0);
}

#[test]
fn stdin_idle_poll_skips_polling_when_shutdown_is_requested() {
    let (read_fd, write_fd) = open_pipe();
    let mut input = StdinInput::with_fd(read_fd);
    let token = CancellationToken::new();
    token.cancel();
    let mut polls = 0usize;
    let outcome = input.read_line_with_idle(&token, false, &mut || {
        polls += 1;
        IdlePollResult::Continue
    }, None);
    assert_eq!(outcome, ReadOutcome::Shutdown);
    assert_eq!(polls, 0);
    assert_eq!(unsafe { libc::close(read_fd) }, 0);
    assert_eq!(unsafe { libc::close(write_fd) }, 0);
}

#[test]
fn stdin_idle_wait_blocks_without_polling_until_the_wake_descriptor_is_signaled() {
    let (read_fd, write_fd) = open_pipe();
    let (wake_read_fd, wake_write_fd) = open_pipe();
    let mut input = StdinInput::with_fd(read_fd);
    let token = CancellationToken::new();
    let polls = Arc::new(AtomicUsize::new(0));
    let polls_thread = Arc::clone(&polls);
    let event = synthetic_event("job_fired", "evt-wake", "woken");
    let handle = thread::spawn(move || {
        let mut poll = || {
            polls_thread.fetch_add(1, Ordering::SeqCst);
            IdlePollResult::ExternalMessage(Box::new(event.clone()))
        };
        input.read_line_with_idle(&token, false, &mut poll, Some(wake_read_fd))
    });
    thread::sleep(Duration::from_millis(150));
    assert_eq!(polls.load(Ordering::SeqCst), 0);
    let byte = [1u8; 1];
    assert_eq!(
        unsafe { libc::write(wake_write_fd, byte.as_ptr().cast(), 1) },
        1
    );
    let outcome = handle.join().expect("reader thread");
    match outcome {
        ReadOutcome::ExternalMessage(delivered) => assert_eq!(delivered.id(), "evt-wake"),
        other => panic!("expected external message, got {other:?}"),
    }
    assert_eq!(polls.load(Ordering::SeqCst), 1);
    assert_eq!(unsafe { libc::close(read_fd) }, 0);
    assert_eq!(unsafe { libc::close(write_fd) }, 0);
    assert_eq!(unsafe { libc::close(wake_read_fd) }, 0);
    assert_eq!(unsafe { libc::close(wake_write_fd) }, 0);
}

#[test]
fn stdin_idle_wait_reads_ready_line_before_polling_ready_wake() {
    let (read_fd, write_fd) = open_pipe();
    let (wake_read_fd, wake_write_fd) = open_pipe();
    assert_eq!(
        unsafe { libc::write(write_fd, b"typed line\n".as_ptr().cast(), 11) },
        11
    );
    let wake_byte = [1u8; 1];
    assert_eq!(
        unsafe { libc::write(wake_write_fd, wake_byte.as_ptr().cast(), 1) },
        1
    );
    let mut input = StdinInput::with_fd(read_fd);
    let token = CancellationToken::new();
    let mut polls = 0usize;
    let outcome = input.read_line_with_idle(&token, false, &mut || {
        polls += 1;
        IdlePollResult::Continue
    }, Some(wake_read_fd));
    assert_eq!(outcome, ReadOutcome::Line("typed line".to_owned()));
    assert_eq!(polls, 0);
    assert_eq!(unsafe { libc::close(read_fd) }, 0);
    assert_eq!(unsafe { libc::close(write_fd) }, 0);
    assert_eq!(unsafe { libc::close(wake_read_fd) }, 0);
    assert_eq!(unsafe { libc::close(wake_write_fd) }, 0);
}

#[test]
fn stdin_idle_wait_returns_shutdown_when_woken_after_cancellation() {
    let (read_fd, write_fd) = open_pipe();
    let (wake_read_fd, wake_write_fd) = open_pipe();
    let mut input = StdinInput::with_fd(read_fd);
    let token = CancellationToken::new();
    let token_thread = token.clone();
    let polls = Arc::new(AtomicUsize::new(0));
    let polls_thread = Arc::clone(&polls);
    let handle = thread::spawn(move || {
        let mut poll = || {
            polls_thread.fetch_add(1, Ordering::SeqCst);
            IdlePollResult::Continue
        };
        input.read_line_with_idle(&token_thread, false, &mut poll, Some(wake_read_fd))
    });
    thread::sleep(Duration::from_millis(50));
    token.cancel();
    let byte = [1u8; 1];
    assert_eq!(
        unsafe { libc::write(wake_write_fd, byte.as_ptr().cast(), 1) },
        1
    );
    let outcome = handle.join().expect("reader thread");
    assert_eq!(outcome, ReadOutcome::Shutdown);
    assert_eq!(polls.load(Ordering::SeqCst), 0);
    assert_eq!(unsafe { libc::close(read_fd) }, 0);
    assert_eq!(unsafe { libc::close(write_fd) }, 0);
    assert_eq!(unsafe { libc::close(wake_read_fd) }, 0);
    assert_eq!(unsafe { libc::close(wake_write_fd) }, 0);
}
