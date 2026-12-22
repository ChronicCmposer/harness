use std::time::Duration;

pub const SUPPORTED_VERSION: &str = "3.15.2";
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);
pub const DEFAULT_OUTPUT_CAP_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PythonEvalConfig {
    pub timeout: Duration,
    pub output_cap_bytes: usize,
}

impl PythonEvalConfig {
    pub fn new(timeout: Duration, output_cap_bytes: usize) -> Self {
        Self {
            timeout,
            output_cap_bytes,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.timeout.is_zero() {
            return Err("timeout must be greater than zero".to_owned());
        }
        if self.output_cap_bytes == 0 {
            return Err("output_cap_bytes must be greater than zero".to_owned());
        }
        Ok(())
    }
}

impl Default for PythonEvalConfig {
    fn default() -> Self {
        Self {
            timeout: DEFAULT_TIMEOUT,
            output_cap_bytes: DEFAULT_OUTPUT_CAP_BYTES,
        }
    }
}
