mod ffi;
mod tool;
mod worker;

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};

use framework::{CancellationToken, ToolResult, cap_tool_output};
use serde_json::{Value, json};

pub use python_eval_config::{
    DEFAULT_OUTPUT_CAP_BYTES, DEFAULT_TIMEOUT, PythonEvalConfig, SUPPORTED_VERSION,
};
pub use tool::PythonEvalTool;
use worker::{ExecutionOutcome, Worker};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PythonEvalError {
    message: String,
}

impl PythonEvalError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for PythonEvalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for PythonEvalError {}

static INTERPRETER_ACTIVE: AtomicBool = AtomicBool::new(false);

struct InterpreterLease;

impl InterpreterLease {
    fn acquire() -> Result<Self, PythonEvalError> {
        if INTERPRETER_ACTIVE
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(PythonEvalError::new(
                "python_eval: another python_eval interpreter is already active in this process",
            ));
        }
        Ok(Self)
    }
}

impl Drop for InterpreterLease {
    fn drop(&mut self) {
        INTERPRETER_ACTIVE.store(false, Ordering::Release);
    }
}

pub struct PythonEval {
    config: PythonEvalConfig,
    worker: Worker,
    _lease: InterpreterLease,
}

impl PythonEval {
    pub fn new(config: PythonEvalConfig) -> Result<Self, PythonEvalError> {
        config.validate().map_err(PythonEvalError::new)?;
        let lease = InterpreterLease::acquire()?;
        let worker = Worker::new(&config).map_err(PythonEvalError::new)?;
        Ok(Self {
            config,
            worker,
            _lease: lease,
        })
    }

    pub fn config(&self) -> &PythonEvalConfig {
        &self.config
    }

    pub fn parallel_safe(&self) -> bool {
        false
    }

    pub fn is_poisoned(&self) -> bool {
        self.worker.is_poisoned()
    }

    pub fn execute(&self, version: &str, code: &str) -> ToolResult {
        let cancellation = CancellationToken::new();
        self.execute_cancellable(version, code, &cancellation)
    }

    pub fn execute_cancellable(
        &self,
        version: &str,
        code: &str,
        cancellation: &CancellationToken,
    ) -> ToolResult {
        if version != SUPPORTED_VERSION {
            return ToolResult::error(format!(
                "python_eval: unsupported Python version '{version}'; supported version is {SUPPORTED_VERSION}"
            ));
        }
        if cancellation.is_cancelled() {
            return ExecutionOutcome::cancelled().into_tool_result(&self.config);
        }
        match self.worker.execute(code, cancellation) {
            Ok(outcome) => outcome.into_tool_result(&self.config),
            Err(message) => ToolResult::error(format!("python_eval: {message}")),
        }
    }
}

impl ExecutionOutcome {
    fn cancelled() -> Self {
        Self {
            exception_type: "CancelledError".to_owned(),
            exception_message: "python_eval cancelled".to_owned(),
            cancelled: true,
            ..Self::default()
        }
    }

    fn into_tool_result(self, config: &PythonEvalConfig) -> ToolResult {
        let cap = config.output_cap_bytes;
        let stdout = cap_tool_output(&self.stdout, cap);
        let stdout_truncated = stdout != self.stdout;
        let stderr = cap_tool_output(&self.stderr, cap);
        let stderr_truncated = stderr != self.stderr;
        let result_truncated = cap_tool_output(&self.result, cap);
        let has_exception = !self.exception_type.is_empty();
        let ok = !has_exception && !self.timed_out && !self.cancelled;
        let result_value = if self.has_result {
            Value::String(result_truncated)
        } else {
            Value::Null
        };
        let exception_value = if has_exception {
            json!({
                "type": self.exception_type,
                "message": self.exception_message,
                "traceback": self.exception_traceback,
            })
        } else {
            Value::Null
        };
        let envelope = json!({
            "ok": ok,
            "result": result_value,
            "stdout": stdout,
            "stderr": stderr,
            "exception": exception_value,
            "truncated": {
                "stdout": stdout_truncated,
                "stderr": stderr_truncated,
            },
            "timed_out": self.timed_out,
            "cancelled": self.cancelled,
        });
        let content = envelope.to_string();
        if ok {
            ToolResult::success(content)
        } else {
            ToolResult::error(content)
        }
    }
}
