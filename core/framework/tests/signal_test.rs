use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicU8, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use framework_core::CancellationToken;
use framework_session::signal::{
    FORCE, GRACEFUL, RUNNING, Shutdown, ShutdownMonitor, ShutdownState, global_signal_state,
    install_signal_handlers, shutdown_notice,
};

fn wait_until(condition: impl Fn() -> bool) -> bool {
    for _ in 0..400 {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    condition()
}

#[test]
fn shutdown_state_transitions_are_two_stage() {
    let shutdown = Shutdown::new();
    assert_eq!(shutdown.raw_state(), RUNNING);
    assert_eq!(shutdown.state(), ShutdownState::Running);
    assert!(!shutdown.is_shutting_down());
    assert!(!shutdown.force_exit_requested());

    assert_eq!(shutdown.trigger(), ShutdownState::ShuttingDown);
    assert_eq!(shutdown.raw_state(), GRACEFUL);
    assert!(shutdown.is_shutting_down());
    assert!(!shutdown.force_exit_requested());

    assert_eq!(shutdown.trigger(), ShutdownState::ForceExit);
    assert_eq!(shutdown.raw_state(), FORCE);
    assert!(shutdown.force_exit_requested());
    assert_eq!(shutdown.trigger(), ShutdownState::ForceExit);
}

#[test]
fn shutdown_requests_promote_once_and_force_overrides() {
    let shutdown = Shutdown::new();
    assert!(shutdown.request_graceful());
    assert_eq!(shutdown.state(), ShutdownState::ShuttingDown);
    assert_eq!(shutdown.raw_state(), GRACEFUL);
    assert!(!shutdown.request_graceful());
    shutdown.request_force();
    assert_eq!(shutdown.state(), ShutdownState::ForceExit);
    assert_eq!(shutdown.raw_state(), FORCE);

    let forced = Shutdown::new();
    forced.request_force();
    assert_eq!(forced.raw_state(), FORCE);
    assert!(!forced.request_graceful());
    assert_eq!(forced.trigger(), ShutdownState::ForceExit);
}

#[test]
fn shutdown_notice_uses_program_label() {
    assert_eq!(
        shutdown_notice("hue-harness"),
        "hue-harness: shutting down gracefully (press Ctrl+C again to force exit)"
    );
    assert_eq!(
        shutdown_notice("harness-cli"),
        "harness-cli: shutting down gracefully (press Ctrl+C again to force exit)"
    );
}

#[test]
fn monitor_cancels_token_for_graceful_and_force_requests() {
    let shutdown = Shutdown::new();
    let token = CancellationToken::new();
    let mut monitor = ShutdownMonitor::start(shutdown.clone(), token.clone(), false, None);
    assert!(!token.is_cancelled());
    assert_eq!(shutdown.trigger(), ShutdownState::ShuttingDown);
    assert!(wait_until(|| token.is_cancelled()));
    monitor.stop();
    assert!(token.is_cancelled());

    let forced = Shutdown::new();
    let forced_token = CancellationToken::new();
    let mut forced_monitor =
        ShutdownMonitor::start(forced.clone(), forced_token.clone(), false, None);
    assert_eq!(forced.trigger(), ShutdownState::ShuttingDown);
    assert_eq!(forced.trigger(), ShutdownState::ForceExit);
    assert!(wait_until(|| {
        forced_token.is_cancelled() && forced.force_exit_requested()
    }));
    forced_monitor.stop();
}

#[test]
fn monitor_stop_joins_worker_thread_idempotently() {
    let source = Arc::new(AtomicU8::new(RUNNING));
    let worker_source = Arc::clone(&source);
    let mut monitor = ShutdownMonitor::start_with(
        Shutdown::new(),
        CancellationToken::new(),
        false,
        None,
        move || worker_source.load(Ordering::SeqCst),
        || {},
        |_| {},
    );
    assert_eq!(Arc::strong_count(&source), 2);
    monitor.stop();
    assert_eq!(Arc::strong_count(&source), 1);
    monitor.stop();
    assert_eq!(Arc::strong_count(&source), 1);
}

#[test]
fn monitor_tracks_injected_signal_state_and_restores_terminal_before_forced_exit_130() {
    let source = Arc::new(AtomicU8::new(RUNNING));
    let worker_source = Arc::clone(&source);
    let restored = Arc::new(AtomicUsize::new(0));
    let worker_restored = Arc::clone(&restored);
    let exit_code = Arc::new(AtomicI32::new(-1));
    let worker_exit_code = Arc::clone(&exit_code);
    let shutdown = Shutdown::new();
    let token = CancellationToken::new();
    let mut monitor = ShutdownMonitor::start_with(
        shutdown.clone(),
        token.clone(),
        true,
        None,
        move || worker_source.load(Ordering::SeqCst),
        move || {
            worker_restored.fetch_add(1, Ordering::SeqCst);
        },
        move |code| {
            worker_exit_code.store(i32::from(code), Ordering::SeqCst);
        },
    );
    assert!(!token.is_cancelled());

    source.store(GRACEFUL, Ordering::SeqCst);
    assert!(wait_until(|| {
        shutdown.state() == ShutdownState::ShuttingDown && token.is_cancelled()
    }));
    assert_eq!(restored.load(Ordering::SeqCst), 0);
    assert_eq!(exit_code.load(Ordering::SeqCst), -1);

    source.store(FORCE, Ordering::SeqCst);
    assert!(wait_until(|| {
        shutdown.force_exit_requested()
            && restored.load(Ordering::SeqCst) == 1
            && exit_code.load(Ordering::SeqCst) == 130
    }));
    monitor.stop();
    assert_eq!(restored.load(Ordering::SeqCst), 1);
    assert_eq!(exit_code.load(Ordering::SeqCst), 130);
}

#[test]
fn monitor_promotes_preexisting_graceful_shutdown_to_forced_exit_on_signal() {
    let source = Arc::new(AtomicU8::new(GRACEFUL));
    let worker_source = Arc::clone(&source);
    let restored = Arc::new(AtomicUsize::new(0));
    let worker_restored = Arc::clone(&restored);
    let exit_code = Arc::new(AtomicI32::new(-1));
    let worker_exit_code = Arc::clone(&exit_code);
    let shutdown = Shutdown::new();
    assert!(shutdown.request_graceful());
    let token = CancellationToken::new();
    let mut monitor = ShutdownMonitor::start_with(
        shutdown.clone(),
        token.clone(),
        true,
        None,
        move || worker_source.load(Ordering::SeqCst),
        move || {
            worker_restored.fetch_add(1, Ordering::SeqCst);
        },
        move |code| {
            worker_exit_code.store(i32::from(code), Ordering::SeqCst);
        },
    );

    assert!(wait_until(|| {
        shutdown.force_exit_requested()
            && token.is_cancelled()
            && restored.load(Ordering::SeqCst) == 1
            && exit_code.load(Ordering::SeqCst) == 130
    }));
    monitor.stop();
    assert_eq!(restored.load(Ordering::SeqCst), 1);
    assert_eq!(exit_code.load(Ordering::SeqCst), 130);
}

#[test]
fn monitor_force_without_signal_watching_skips_terminal_restore_and_process_exit() {
    let restored = Arc::new(AtomicUsize::new(0));
    let worker_restored = Arc::clone(&restored);
    let exit_code = Arc::new(AtomicI32::new(-1));
    let worker_exit_code = Arc::clone(&exit_code);
    let shutdown = Shutdown::new();
    let token = CancellationToken::new();
    let mut monitor = ShutdownMonitor::start_with(
        shutdown.clone(),
        token.clone(),
        false,
        None,
        || FORCE,
        move || {
            worker_restored.fetch_add(1, Ordering::SeqCst);
        },
        move |code| {
            worker_exit_code.store(i32::from(code), Ordering::SeqCst);
        },
    );

    shutdown.request_force();
    assert!(wait_until(|| token.is_cancelled()));
    monitor.stop();
    assert_eq!(restored.load(Ordering::SeqCst), 0);
    assert_eq!(exit_code.load(Ordering::SeqCst), -1);
}

#[test]
fn signal_handlers_expose_two_stage_global_state() {
    let installed = Shutdown::install().expect("install handlers");
    assert_eq!(installed.state(), ShutdownState::Running);
    assert_eq!(global_signal_state(), RUNNING);
    assert_eq!(unsafe { libc::raise(libc::SIGINT) }, 0);
    assert_eq!(global_signal_state(), GRACEFUL);
    assert_eq!(unsafe { libc::raise(libc::SIGTERM) }, 0);
    assert_eq!(global_signal_state(), FORCE);
    install_signal_handlers().expect("reset handlers");
    assert_eq!(global_signal_state(), RUNNING);
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_DFL);
        libc::signal(libc::SIGTERM, libc::SIG_DFL);
    }
}
