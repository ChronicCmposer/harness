use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use framework_core::CancellationToken;

use crate::input::notify_wake_fd;

pub const RUNNING: u8 = 0;
pub const GRACEFUL: u8 = 1;
pub const FORCE: u8 = 2;

static GLOBAL_SIGNAL_STATE: AtomicU8 = AtomicU8::new(RUNNING);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownState {
    Running,
    ShuttingDown,
    ForceExit,
}

extern "C" fn handle_signal(_signal: libc::c_int) {
    let promoted = GLOBAL_SIGNAL_STATE.compare_exchange(
        RUNNING,
        GRACEFUL,
        Ordering::SeqCst,
        Ordering::SeqCst,
    );
    if promoted.is_err() {
        GLOBAL_SIGNAL_STATE.store(FORCE, Ordering::SeqCst);
    }
}

fn signal_action() -> libc::sigaction {
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = handle_signal as *const () as libc::sighandler_t;
        libc::sigemptyset(&mut action.sa_mask);
        action.sa_flags = 0;
        action
    }
}

fn install_signal(signal: libc::c_int) -> io::Result<()> {
    let action = signal_action();
    if unsafe { libc::sigaction(signal, &action, std::ptr::null_mut()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn restore_signal_handlers(saved: &[(libc::c_int, libc::sigaction)]) {
    for (signal, action) in saved.iter().rev() {
        unsafe {
            libc::sigaction(*signal, action, std::ptr::null_mut());
        }
    }
}

pub struct SignalHandlerRestore {
    saved: Vec<(libc::c_int, libc::sigaction)>,
    previous_state: u8,
}

impl SignalHandlerRestore {
    pub fn install() -> io::Result<Self> {
        let previous_state = GLOBAL_SIGNAL_STATE.swap(RUNNING, Ordering::SeqCst);
        let action = signal_action();
        let mut saved = Vec::with_capacity(2);
        for signal in [libc::SIGINT, libc::SIGTERM] {
            let mut previous: libc::sigaction = unsafe { std::mem::zeroed() };
            if unsafe { libc::sigaction(signal, &action, &mut previous) } != 0 {
                let error = io::Error::last_os_error();
                restore_signal_handlers(&saved);
                GLOBAL_SIGNAL_STATE.store(previous_state, Ordering::SeqCst);
                return Err(error);
            }
            saved.push((signal, previous));
        }
        Ok(Self {
            saved,
            previous_state,
        })
    }
}

impl Drop for SignalHandlerRestore {
    fn drop(&mut self) {
        restore_signal_handlers(&self.saved);
        GLOBAL_SIGNAL_STATE.store(self.previous_state, Ordering::SeqCst);
    }
}

pub fn install_signal_handlers() -> io::Result<()> {
    GLOBAL_SIGNAL_STATE.store(RUNNING, Ordering::SeqCst);
    install_signal(libc::SIGINT)?;
    install_signal(libc::SIGTERM)
}

pub fn global_signal_state() -> u8 {
    GLOBAL_SIGNAL_STATE.load(Ordering::SeqCst)
}

pub fn shutdown_notice(program_label: &str) -> String {
    format!("{program_label}: shutting down gracefully (press Ctrl+C again to force exit)")
}

#[derive(Debug, Clone)]
pub struct Shutdown {
    state: Arc<AtomicU8>,
}

impl Default for Shutdown {
    fn default() -> Self {
        Self::new()
    }
}

impl Shutdown {
    pub fn new() -> Self {
        Self {
            state: Arc::new(AtomicU8::new(RUNNING)),
        }
    }

    pub fn install() -> io::Result<Self> {
        install_signal_handlers()?;
        Ok(Self::new())
    }

    pub fn trigger(&self) -> ShutdownState {
        loop {
            match self.state.load(Ordering::SeqCst) {
                RUNNING => {
                    if self
                        .state
                        .compare_exchange(
                            RUNNING,
                            GRACEFUL,
                            Ordering::SeqCst,
                            Ordering::SeqCst,
                        )
                        .is_ok()
                    {
                        return ShutdownState::ShuttingDown;
                    }
                }
                GRACEFUL => {
                    if self
                        .state
                        .compare_exchange(
                            GRACEFUL,
                            FORCE,
                            Ordering::SeqCst,
                            Ordering::SeqCst,
                        )
                        .is_ok()
                    {
                        return ShutdownState::ForceExit;
                    }
                }
                _ => return ShutdownState::ForceExit,
            }
        }
    }

    pub fn request_graceful(&self) -> bool {
        self.state
            .compare_exchange(RUNNING, GRACEFUL, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    pub fn request_force(&self) {
        self.state.store(FORCE, Ordering::SeqCst);
    }

    pub fn raw_state(&self) -> u8 {
        self.state.load(Ordering::SeqCst)
    }

    pub fn state(&self) -> ShutdownState {
        match self.raw_state() {
            RUNNING => ShutdownState::Running,
            GRACEFUL => ShutdownState::ShuttingDown,
            _ => ShutdownState::ForceExit,
        }
    }

    pub fn is_shutting_down(&self) -> bool {
        self.raw_state() != RUNNING
    }

    pub fn force_exit_requested(&self) -> bool {
        self.raw_state() == FORCE
    }
}

fn process_exit(code: u8) {
    std::process::exit(i32::from(code));
}

pub struct ShutdownMonitor {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl ShutdownMonitor {
    pub fn start(
        shutdown: Shutdown,
        cancellation: CancellationToken,
        watch_signals: bool,
        wake_fd: Option<libc::c_int>,
    ) -> Self {
        Self::start_with(
            shutdown,
            cancellation,
            watch_signals,
            wake_fd,
            global_signal_state,
            crate::editor::restore_terminal_state,
            process_exit,
        )
    }

    pub fn start_with<S, R, X>(
        shutdown: Shutdown,
        cancellation: CancellationToken,
        watch_signals: bool,
        wake_fd: Option<libc::c_int>,
        signal_state: S,
        restore_terminal: R,
        exit: X,
    ) -> Self
    where
        S: Fn() -> u8 + Send + 'static,
        R: Fn() + Send + 'static,
        X: Fn(u8) + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            let mut last_signal = RUNNING;
            let mut wake_sent = false;
            loop {
                if stop_thread.load(Ordering::SeqCst) {
                    break;
                }
                if watch_signals {
                    let current = signal_state();
                    if current != last_signal {
                        last_signal = current;
                        if current >= FORCE {
                            shutdown.request_force();
                        } else if current == GRACEFUL {
                            if shutdown.is_shutting_down() {
                                shutdown.request_force();
                            } else {
                                shutdown.request_graceful();
                            }
                        }
                    }
                }
                if shutdown.is_shutting_down() {
                    cancellation.cancel();
                    if !wake_sent {
                        wake_sent = true;
                        if let Some(fd) = wake_fd {
                            notify_wake_fd(fd);
                        }
                    }
                }
                if shutdown.force_exit_requested() {
                    if watch_signals {
                        restore_terminal();
                        exit(130);
                    }
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
        });
        Self {
            stop,
            handle: Some(handle),
        }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ShutdownMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}
