use std::time::Duration;

include!(env!("PYTHON_EVAL_CONFIG_VERSION_RS"));
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);
pub const DEFAULT_OUTPUT_CAP_BYTES: usize = 16 * 1024;
pub const DEFAULT_STDOUT_TRUNCATION_BYTES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PythonEvalConfig {
    pub timeout: Duration,
    pub output_cap_bytes: usize,
    pub stdout_truncation_bytes: usize,
}

impl PythonEvalConfig {
    pub fn new(timeout: Duration, output_cap_bytes: usize) -> Self {
        Self {
            timeout,
            output_cap_bytes,
            stdout_truncation_bytes: DEFAULT_STDOUT_TRUNCATION_BYTES,
        }
    }

    pub fn with_stdout_truncation_bytes(mut self, stdout_truncation_bytes: usize) -> Self {
        self.stdout_truncation_bytes = stdout_truncation_bytes;
        self
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.timeout.is_zero() {
            return Err("timeout must be greater than zero".to_owned());
        }
        if self.output_cap_bytes == 0 {
            return Err("output_cap_bytes must be greater than zero".to_owned());
        }
        if self.stdout_truncation_bytes == 0 {
            return Err("stdout_truncation_bytes must be greater than zero".to_owned());
        }
        Ok(())
    }
}

impl Default for PythonEvalConfig {
    fn default() -> Self {
        Self {
            timeout: DEFAULT_TIMEOUT,
            output_cap_bytes: DEFAULT_OUTPUT_CAP_BYTES,
            stdout_truncation_bytes: DEFAULT_STDOUT_TRUNCATION_BYTES,
        }
    }
}
