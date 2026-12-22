use std::env;
use std::fs;
use std::path::PathBuf;

use framework::Tool;
use python_eval::{PythonEvalConfig, PythonEvalTool, SUPPORTED_VERSION};
use serde_json::{Value, json};

fn parse_envelope(content: &str) -> Value {
    serde_json::from_str(content)
        .unwrap_or_else(|error| panic!("expected JSON result envelope: {error}: {content}"))
}

#[test]
fn tool_runs_from_embedded_stdlib_without_external_python_files() {
    let previous_cwd = env::current_dir().expect("current directory");
    let base = env::var_os("TEST_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir);
    let empty_dir = base.join(format!(
        "python_eval_tool_self_contained_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&empty_dir);
    fs::create_dir_all(&empty_dir).expect("create temp directory");
    assert_eq!(
        fs::read_dir(&empty_dir).expect("read temp directory").count(),
        0
    );

    let python_variables = env::vars_os()
        .filter(|(key, _)| key.to_string_lossy().starts_with("PYTHON"))
        .map(|(key, value)| (key, value))
        .collect::<Vec<_>>();
    for (key, _) in &python_variables {
        unsafe { env::remove_var(key) };
    }
    env::set_current_dir(&empty_dir).expect("enter empty directory");

    let tool = PythonEvalTool::new(PythonEvalConfig::default()).expect("initialize python_eval tool");

    let execution = tool.execute(&json!({
        "version": SUPPORTED_VERSION,
        "code": concat!(
            "import json, math, ast, re, decimal, sqlite3, ssl, pathlib, datetime, collections, traceback\n",
            "def compute(value):\n",
            "    payload = {'value': value, 'squares': [n * n for n in range(4)]}\n",
            "    encoded = json.dumps(payload, sort_keys=True)\n",
            "    decoded = json.loads(encoded)\n",
            "    return decoded['value'] + int(math.sqrt(16)) + len(ast.literal_eval('[1, 2, 3]'))\n",
            "compute(5)\n"
        )
    }));
    assert!(!execution.is_error, "{}", execution.content);
    let value = parse_envelope(&execution.content);
    assert_eq!(value["ok"], true);
    assert_eq!(value["result"], "12");

    let path_probe = tool.execute(&json!({
        "version": SUPPORTED_VERSION,
        "code": "import json\njson.__file__\n"
    }));
    assert!(!path_probe.is_error, "{}", path_probe.content);
    let value = parse_envelope(&path_probe.content);
    let path_repr = value["result"].as_str().expect("path repr");
    assert!(path_repr.contains("/proc/self/fd/"));
    assert!(!path_repr.contains("/usr/lib/python"));
    assert!(!path_repr.contains("site-packages"));

    assert_eq!(
        fs::read_dir(&empty_dir).expect("read temp directory").count(),
        0
    );

    drop(tool);
    assert_eq!(
        fs::read_dir(&empty_dir).expect("read temp directory").count(),
        0
    );

    env::set_current_dir(previous_cwd).expect("restore current directory");
    let _ = fs::remove_dir_all(&empty_dir);
}
