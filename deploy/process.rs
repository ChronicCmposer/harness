use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

pub(crate) struct RunOutput {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

impl RunOutput {
    pub(crate) fn success(&self) -> bool {
        self.code == Some(0)
    }
}

pub(crate) fn status_suffix(code: Option<i32>) -> String {
    match code {
        Some(code) => format!(" with exit status {code}"),
        None => " with a signal".to_string(),
    }
}

pub(crate) fn describe_streams(output: &RunOutput) -> String {
    let stderr = output.stderr.trim();
    let stdout = output.stdout.trim();
    match (stderr.is_empty(), stdout.is_empty()) {
        (false, false) => format!("stderr: {stderr}; stdout: {stdout}"),
        (false, true) => format!("stderr: {stderr}"),
        (true, false) => format!("stdout: {stdout}"),
        (true, true) => "no output".to_string(),
    }
}

const MAX_CAPTURE_BYTES: usize = 1024 * 1024;
const READER_GRACE: Duration = Duration::from_secs(2);

fn terminate_process_group(pid: u32) {
    // SAFETY: kill(2) with a negative pid targets the process group created by
    // process_group(0) for this child; the value comes from Child::id().
    unsafe {
        libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
    }
}

fn start_reader<R: Read + Send + 'static>(mut reader: R) -> Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut captured = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    let remaining = MAX_CAPTURE_BYTES.saturating_sub(captured.len());
                    captured.extend_from_slice(&buffer[..read.min(remaining)]);
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        let _ = sender.send(captured);
    });
    receiver
}

fn collect_captured(receiver: &Receiver<Vec<u8>>) -> Vec<u8> {
    match receiver.recv_timeout(READER_GRACE) {
        Ok(bytes) => bytes,
        Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => Vec::new(),
    }
}

pub(crate) fn run_bounded(
    program: &Path,
    args: &[String],
    timeout: Duration,
) -> Result<RunOutput, String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = command
        .spawn()
        .map_err(|error| format!("spawn {}: {error}", program.display()))?;
    let pid = child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (stdout, stderr) = match (stdout, stderr) {
        (Some(stdout), Some(stderr)) => (stdout, stderr),
        _ => {
            terminate_process_group(pid);
            let _ = child.wait();
            return Err(format!("capture output of {}", program.display()));
        }
    };
    let stdout_rx = start_reader(stdout);
    let stderr_rx = start_reader(stderr);

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    terminate_process_group(pid);
                    let _ = child.wait();
                    return Err(format!(
                        "timed out after {} second(s)",
                        timeout.as_secs()
                    ));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => {
                terminate_process_group(pid);
                let _ = child.wait();
                return Err(format!("wait for {}: {error}", program.display()));
            }
        }
    };
    // Reap any descendants that inherited the capture pipes and outlived the
    // direct child; otherwise a reader could stay blocked past the timeout.
    terminate_process_group(pid);
    let stdout = collect_captured(&stdout_rx);
    let stderr = collect_captured(&stderr_rx);
    Ok(RunOutput {
        code: status.code(),
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "harness-process-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn write_shim(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("shim");
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn drains_large_output_and_kills_surviving_descendants() {
        let dir = temp_dir("largeoutput");
        let shim = write_shim(
            &dir,
            "#!/bin/sh\n\
             i=0\n\
             while [ \"$i\" -lt 4000 ]; do\n\
               printf 'stdout-line-%06d-XXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX\\n' \"$i\"\n\
               printf 'stderr-line-%06d-XXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX\\n' \"$i\" >&2\n\
               i=$((i + 1))\n\
             done\n\
             sleep 30 &\n\
             printf 'PLAYWRIGHT_SMOKE_OK\\n'\n\
             exit 0\n",
        );
        let start = Instant::now();
        let output = run_bounded(&shim, &["run".to_string()], Duration::from_secs(5)).unwrap();
        assert!(output.success(), "stderr: {}", output.stderr);
        assert!(output.stdout.contains("PLAYWRIGHT_SMOKE_OK"));
        assert!(output.stdout.len() > 100_000);
        assert!(output.stderr.len() > 100_000);
        assert!(start.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
