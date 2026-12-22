use framework::{Tool, ToolResult, malformed_arguments, require_object};
use serde_json::{Value, json};

use crate::{PythonEval, PythonEvalConfig, PythonEvalError, SUPPORTED_VERSION};

const DESCRIPTION: &str = concat!(
    "Evaluate Python 3.15.2 code (the only supported version) as a full module: ",
    "top-level statements, imports, and definitions run, and a trailing top-level ",
    "expression's repr is returned as result. Output is a JSON result envelope in ",
    "content with ok, result, stdout, stderr, exception, truncated, and timed_out fields. ",
    "Default limits are a 5 second timeout and 16 KiB UTF-8-safe head+tail caps per ",
    "stream and result. Runs with an embedded self-contained Python stdlib and requires ",
    "no external Python or stdlib files. Thread creation is disabled; threading, ",
    "multiprocessing, pickle, and ctypes are denied; os.environ is a sanitized copy. ",
    "Child-process and subprocess launching is allowed, and child processes inherit the ",
    "host uid, filesystem, network, and environment and are outside Python restrictions. ",
    "SOFT SANDBOX, NOT A SECURITY BOUNDARY: code runs in-process with the host's uid, ",
    "filesystem, and network; a CPython crash can kill the host, blocking C calls cannot ",
    "be interrupted, and object-traversal or child-process escapes can bypass Python-level ",
    "restrictions."
);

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
}

impl Tool for PythonEvalTool {
    fn name(&self) -> &str {
        "python_eval"
    }

    fn description(&self) -> &str {
        DESCRIPTION
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "version": {
                    "type": "string",
                    "enum": [SUPPORTED_VERSION],
                    "description": "Python interpreter version to use; 3.15.2 is the only supported version."
                },
                "code": {
                    "type": "string",
                    "description": "Python 3.15.2 module source to execute in a fresh namespace; top-level statements, imports, and definitions run, and the repr of a trailing top-level expression is returned as result."
                }
            },
            "required": ["version", "code"],
            "additionalProperties": false
        })
    }

    fn execute(&self, arguments: &Value) -> ToolResult {
        let object = match require_object(self.name(), arguments) {
            Ok(object) => object,
            Err(result) => return result,
        };
        if let Some(key) = object
            .keys()
            .find(|key| !matches!(key.as_str(), "version" | "code"))
        {
            return malformed_arguments(self.name(), &format!("unexpected argument '{key}'"));
        }
        let Some(version) = object.get("version").and_then(Value::as_str) else {
            return malformed_arguments(
                self.name(),
                &format!(
                    "version must be a string; supported Python version is {SUPPORTED_VERSION}"
                ),
            );
        };
        let Some(code) = object.get("code").and_then(Value::as_str) else {
            return malformed_arguments(self.name(), "code must be a string");
        };
        self.eval.execute(version, code)
    }

    fn parallel_safe(&self) -> bool {
        false
    }
}
