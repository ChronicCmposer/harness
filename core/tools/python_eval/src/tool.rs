use std::sync::OnceLock;

use framework::{CancellationToken, Tool, ToolResult, malformed_arguments, require_object};
use serde_json::{Value, json};

use crate::{PythonEval, PythonEvalConfig, PythonEvalError, SUPPORTED_VERSION};

fn description() -> &'static str {
    static DESCRIPTION: OnceLock<String> = OnceLock::new();
    DESCRIPTION.get_or_init(|| {
        format!(
            concat!(
                "Evaluate Python {} code (the only supported version) as a full module: ",
                "top-level statements, imports, and definitions run, and a trailing top-level ",
                "expression's repr is returned as result. Output is a JSON result envelope in ",
                "content with ok, result, stdout, stderr, exception, truncated, and timed_out fields. ",
                "Default limits are a 5 second timeout and 16 KiB UTF-8-safe head+tail caps per ",
                "stream and result, plus spill of stdout longer than a configurable truncation limit ",
                "(256 bytes by default) to an absolute-path temp file. Stdout over the configured limit ",
                "is replaced with its first configured number of bytes plus a truncation notice ",
                "containing the absolute path of a temp file holding the full stdout. ",
                "Runs with an embedded self-contained Python stdlib and requires ",
                "no external Python or stdlib files. Thread creation is disabled; threading, ",
                "multiprocessing, pickle, and ctypes are denied; os.environ is a sanitized copy. ",
                "Child-process and subprocess launching is allowed, and child processes inherit the ",
                "host uid, filesystem, network, and environment and are outside Python restrictions. ",
                "SOFT SANDBOX, NOT A SECURITY BOUNDARY: code runs in-process with the host's uid, ",
                "filesystem, and network; a CPython crash can kill the host, blocking C calls cannot ",
                "be interrupted, and object-traversal or child-process escapes can bypass Python-level ",
                "restrictions."
            ),
            SUPPORTED_VERSION
        )
    })
}

pub struct PythonEvalTool {
    eval: PythonEval,
}

impl PythonEvalTool {
    pub fn new(config: PythonEvalConfig) -> Result<Self, PythonEvalError> {
        Ok(Self {
            eval: PythonEval::new(config)?,
        })
    }

    pub fn config(&self) -> &PythonEvalConfig {
        self.eval.config()
    }

    pub fn is_poisoned(&self) -> bool {
        self.eval.is_poisoned()
    }

    fn parse_arguments<'a>(
        &self,
        arguments: &'a Value,
    ) -> Result<(&'a str, &'a str), ToolResult> {
        let object = require_object(self.name(), arguments)?;
        if let Some(key) = object
            .keys()
            .find(|key| !matches!(key.as_str(), "version" | "code"))
        {
            return Err(malformed_arguments(
                self.name(),
                &format!("unexpected argument '{key}'"),
            ));
        }
        let version = match object.get("version") {
            None => {
                return Err(malformed_arguments(
                    self.name(),
                    &format!(
                        "missing required argument 'version'. Arguments must include both 'version' and 'code', for example {{\"version\":\"{SUPPORTED_VERSION}\",\"code\":\"<python source>\"}}."
                    ),
                ));
            }
            Some(Value::String(value)) => value.as_str(),
            Some(_) => {
                return Err(malformed_arguments(
                    self.name(),
                    &format!(
                        "'version' must be the string \"{SUPPORTED_VERSION}\". Include both required arguments, for example {{\"version\":\"{SUPPORTED_VERSION}\",\"code\":\"<python source>\"}}."
                    ),
                ));
            }
        };
        let Some(code) = object.get("code").and_then(Value::as_str) else {
            return Err(malformed_arguments(self.name(), "code must be a string"));
        };
        Ok((version, code))
    }
}

impl Tool for PythonEvalTool {
    fn name(&self) -> &str {
        "python_eval"
    }

    fn description(&self) -> &str {
        description()
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "version": {
                    "type": "string",
                    "enum": [SUPPORTED_VERSION],
                    "description": format!(
                        "Python interpreter version to use; {SUPPORTED_VERSION} is the only supported version. This argument is required alongside code."
                    )
                },
                "code": {
                    "type": "string",
                    "description": format!(
                        "Python {SUPPORTED_VERSION} module source to execute in a fresh namespace; top-level statements, imports, and definitions run, and the repr of a trailing top-level expression is returned as result."
                    )
                }
            },
            "required": ["version", "code"],
            "additionalProperties": false
        })
    }

    fn execute(&self, arguments: &Value) -> ToolResult {
        match self.parse_arguments(arguments) {
            Ok((version, code)) => self.eval.execute(version, code),
            Err(result) => result,
        }
    }

    fn execute_cancellable(
        &self,
        arguments: &Value,
        cancellation: &CancellationToken,
    ) -> ToolResult {
        match self.parse_arguments(arguments) {
            Ok((version, code)) => self.eval.execute_cancellable(version, code, cancellation),
            Err(result) => result,
        }
    }

    fn parallel_safe(&self) -> bool {
        false
    }
}
