use std::fs;
use std::path::Path;
use std::time::Duration;

use framework::TOOL_OUTPUT_ELISION_MARKER;
use python_eval::{PythonEval, PythonEvalConfig, SUPPORTED_VERSION};
use serde_json::Value;

fn parse_result(content: &str) -> Value {
    serde_json::from_str(content).expect("result content must be JSON")
}

#[test]
fn basic_semantics() {
    let defaults = PythonEvalConfig::default();
    assert_eq!(defaults.timeout, Duration::from_secs(5));
    assert_eq!(defaults.output_cap_bytes, 16 * 1024);
    assert_eq!(defaults.stdout_truncation_bytes, 256);

    let config = PythonEvalConfig::new(Duration::from_secs(5), 64);
    let eval = PythonEval::new(config.clone()).expect("initialize python_eval");
    assert_eq!(config.stdout_truncation_bytes, 256);
    assert_eq!(eval.config(), &config);
    assert!(!eval.parallel_safe());
    assert!(!eval.is_poisoned());

    let mismatch = eval.execute("3.14.0", "1 + 1");
    assert!(mismatch.is_error);
    assert!(!mismatch.content.starts_with('{'));
    assert!(mismatch.content.contains(SUPPORTED_VERSION));

    let mismatch_minor = eval.execute("3.15", "1 + 1");
    assert!(mismatch_minor.is_error);
    assert!(!mismatch_minor.content.starts_with('{'));
    assert!(mismatch_minor.content.contains(SUPPORTED_VERSION));

    let translation_unit = eval.execute(
        SUPPORTED_VERSION,
        concat!(
            "import math\n",
            "def square(value):\n",
            "    return value * value\n",
            "total = square(3) + int(math.sqrt(16))\n",
            "print('out')\n",
            "total\n",
        ),
    );
    assert!(!translation_unit.is_error, "{:?}", translation_unit);
    let value = parse_result(&translation_unit.content);
    assert_eq!(value["ok"], true);
    assert_eq!(value["result"], "13");
    assert_eq!(value["stdout"], "out\n");
    assert_eq!(value["stderr"], "");
    assert_eq!(value["exception"], Value::Null);
    assert_eq!(value["truncated"]["stdout"], false);
    assert_eq!(value["truncated"]["stderr"], false);
    assert_eq!(value["timed_out"], false);

    let no_expression = eval.execute(SUPPORTED_VERSION, "value = 1\n");
    assert!(!no_expression.is_error);
    let value = parse_result(&no_expression.content);
    assert_eq!(value["ok"], true);
    assert_eq!(value["result"], Value::Null);

    let none_expression = eval.execute(SUPPORTED_VERSION, "None\n");
    assert!(!none_expression.is_error);
    let value = parse_result(&none_expression.content);
    assert_eq!(value["result"], "None");

    let empty_module = eval.execute(SUPPORTED_VERSION, "");
    assert!(!empty_module.is_error);
    let value = parse_result(&empty_module.content);
    assert_eq!(value["ok"], true);
    assert_eq!(value["result"], Value::Null);
    assert_eq!(value["stdout"], "");
    assert_eq!(value["stderr"], "");

    let stream_capture = eval.execute(
        SUPPORTED_VERSION,
        "print('hello')\nimport warnings\nwarnings.warn('oops')\n",
    );
    assert!(!stream_capture.is_error);
    let value = parse_result(&stream_capture.content);
    assert_eq!(value["ok"], true);
    assert_eq!(value["result"], "None");
    assert_eq!(value["stdout"], "hello\n");
    assert!(
        value["stderr"]
            .as_str()
            .expect("stderr")
            .contains("oops")
    );

    let first_call = eval.execute(SUPPORTED_VERSION, "x = 42\n");
    assert!(!first_call.is_error);
    let fresh_namespace = eval.execute(SUPPORTED_VERSION, "x\n");
    assert!(fresh_namespace.is_error);
    let value = parse_result(&fresh_namespace.content);
    assert_eq!(value["ok"], false);
    assert_eq!(value["exception"]["type"], "NameError");
    assert!(
        value["exception"]["traceback"]
            .as_str()
            .expect("traceback string")
            .contains("<python_eval>")
    );

    let compile_error = eval.execute(SUPPORTED_VERSION, "def broken(:\n");
    assert!(compile_error.is_error);
    let value = parse_result(&compile_error.content);
    assert_eq!(value["ok"], false);
    assert_eq!(value["result"], Value::Null);
    assert_eq!(value["exception"]["type"], "SyntaxError");
    assert!(!value["exception"]["message"].as_str().expect("message").is_empty());
    let traceback = value["exception"]["traceback"]
        .as_str()
        .expect("traceback");
    assert!(traceback.contains("<python_eval>"));
    assert!(!traceback.contains("<python_eval_harness>"));

    let runtime_error = eval.execute(
        SUPPORTED_VERSION,
        concat!(
            "def explode():\n",
            "    raise ValueError('boom')\n",
            "print('before')\n",
            "explode()\n",
        ),
    );
    assert!(runtime_error.is_error);
    let value = parse_result(&runtime_error.content);
    assert_eq!(value["ok"], false);
    assert_eq!(value["stdout"], "before\n");
    assert_eq!(value["timed_out"], false);
    assert_eq!(value["exception"]["type"], "ValueError");
    assert_eq!(value["exception"]["message"], "boom");
    let traceback = value["exception"]["traceback"]
        .as_str()
        .expect("traceback");
    assert!(traceback.contains("<python_eval>"));
    assert!(traceback.contains("in explode"));
    assert!(traceback.contains("ValueError: boom"));
    assert!(!traceback.contains("<python_eval_harness>"));

    let truncated_output = eval.execute(
        SUPPORTED_VERSION,
        "import warnings\nprint('a' * 200)\nwarnings.warn('b')\n'a' * 200\n",
    );
    assert!(!truncated_output.is_error);
    let value = parse_result(&truncated_output.content);
    assert_eq!(value["ok"], true);
    assert_eq!(value["truncated"]["stdout"], true);
    assert_eq!(value["truncated"]["stderr"], false);
    let stdout = value["stdout"].as_str().expect("stdout");
    assert!(stdout.contains(TOOL_OUTPUT_ELISION_MARKER));
    assert!(stdout.len() <= 64);
    assert!(stdout.starts_with('a'));
    assert!(stdout.trim_end().ends_with('a'));
    let result = value["result"].as_str().expect("result");
    assert!(result.contains(TOOL_OUTPUT_ELISION_MARKER));
    assert!(result.len() <= 64);

    let utf8_truncated = eval.execute(SUPPORTED_VERSION, "'é' * 100\n");
    assert!(!utf8_truncated.is_error);
    let value = parse_result(&utf8_truncated.content);
    let result = value["result"].as_str().expect("result");
    assert!(result.contains(TOOL_OUTPUT_ELISION_MARKER));
    assert!(result.len() <= 64);
    assert!(result.contains('é'));
}

fn spilled_path(text: &str) -> &str {
    let marker = "full output saved to ";
    let start = text.find(marker).expect("truncation notice with temp path") + marker.len();
    let end = start + text[start..].find(']').expect("closing bracket of temp path");
    &text[start..end]
}

#[test]
fn output_spilling_to_temp_file() {
    let eval = PythonEval::new(PythonEvalConfig::default()).expect("initialize python_eval");
    let full_stdout = "a".repeat(300);
    let stdout_result = eval.execute(
        SUPPORTED_VERSION,
        &format!("print('{full_stdout}', end='')\n"),
    );
    assert!(!stdout_result.is_error, "{}", stdout_result.content);
    let value = parse_result(&stdout_result.content);
    assert_eq!(value["truncated"]["stdout"], true);
    let stdout = value["stdout"].as_str().expect("stdout string");
    assert!(stdout.starts_with(&"a".repeat(256)), "{stdout}");
    assert!(stdout.contains("first 256 bytes"), "{stdout}");
    assert!(stdout.contains("output truncated"), "{stdout}");
    let path = spilled_path(stdout);
    assert!(Path::new(path).is_absolute(), "path is not absolute: {path}");
    assert_eq!(fs::read_to_string(path).expect("read spilled stdout"), full_stdout);
    let _ = fs::remove_file(path);

    let full_result = format!("'{}'", "b".repeat(300));
    let result_output = eval.execute(SUPPORTED_VERSION, &format!("{full_result}\n"));
    assert!(!result_output.is_error, "{}", result_output.content);
    let value = parse_result(&result_output.content);
    assert_eq!(value["result"], full_result.as_str());
    assert!(
        !value["result"]
            .as_str()
            .expect("result string")
            .contains("output truncated")
    );

    drop(eval);
    let custom_eval = PythonEval::new(
        PythonEvalConfig::default().with_stdout_truncation_bytes(16),
    )
    .expect("initialize python_eval with custom truncation");
    let custom_result = custom_eval.execute(
        SUPPORTED_VERSION,
        &format!("print('{full_stdout}', end='')\n"),
    );
    assert!(!custom_result.is_error, "{}", custom_result.content);
    let value = parse_result(&custom_result.content);
    assert_eq!(value["truncated"]["stdout"], true);
    let stdout = value["stdout"].as_str().expect("stdout string");
    assert!(stdout.starts_with(&"a".repeat(16)), "{stdout}");
    assert!(!stdout.starts_with(&"a".repeat(17)), "{stdout}");
    assert!(stdout.contains("first 16 bytes"), "{stdout}");
    assert!(!stdout.contains("256"), "{stdout}");
    let path = spilled_path(stdout);
    assert!(Path::new(path).is_absolute(), "path is not absolute: {path}");
    assert_eq!(fs::read_to_string(path).expect("read spilled stdout"), full_stdout);
    let _ = fs::remove_file(path);
}
