use std::env;
use std::fs;
use std::path::PathBuf;

use python_eval::{PythonEval, PythonEvalConfig, SUPPORTED_VERSION};
use serde_json::Value;

fn parse_result(content: &str) -> Value {
    serde_json::from_str(content).expect("result content must be JSON")
}

#[test]
fn self_contained_runtime() {
    let previous_cwd = env::current_dir().expect("current directory");
    let base = env::var_os("TEST_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir);
    let empty_dir = base.join(format!(
        "python_eval_self_contained_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&empty_dir);
    fs::create_dir_all(&empty_dir).expect("create temp directory");
    assert_eq!(fs::read_dir(&empty_dir).expect("read temp directory").count(), 0);

    let python_variables = env::vars_os()
        .filter(|(key, _)| key.to_string_lossy().starts_with("PYTHON"))
        .map(|(key, value)| (key, value))
        .collect::<Vec<_>>();
    for (key, _) in &python_variables {
        unsafe { env::remove_var(key) };
    }
    env::set_current_dir(&empty_dir).expect("enter empty directory");

    let eval = PythonEval::new(PythonEvalConfig::default()).expect("initialize python_eval");

    let allowed_imports = eval.execute(
        SUPPORTED_VERSION,
        concat!(
            "import json, math, ast, re, decimal, sqlite3, ssl, pathlib, datetime, collections, traceback\n",
            "def compute(value):\n",
            "    payload = {'value': value, 'squares': [n * n for n in range(4)]}\n",
            "    encoded = json.dumps(payload, sort_keys=True)\n",
            "    decoded = json.loads(encoded)\n",
            "    return decoded['value'] + int(math.sqrt(16)) + len(ast.literal_eval('[1, 2, 3]'))\n",
            "compute(5)\n",
        ),
    );
    assert!(!allowed_imports.is_error);
    let value = parse_result(&allowed_imports.content);
    assert_eq!(value["ok"], true);
    assert_eq!(value["result"], "12");

    let path_probe = eval.execute(SUPPORTED_VERSION, "import json\njson.__file__\n");
    assert!(!path_probe.is_error);
    let value = parse_result(&path_probe.content);
    let path_repr = value["result"].as_str().expect("path repr");
    assert!(path_repr.contains("/proc/self/fd/"));
    assert!(!path_repr.contains("/usr/lib/python"));
    assert!(!path_repr.contains("site-packages"));

    let fresh_cwd_probe = eval.execute(SUPPORTED_VERSION, "2 + 2\n");
    assert!(!fresh_cwd_probe.is_error);
    let value = parse_result(&fresh_cwd_probe.content);
    assert_eq!(value["result"], "4");

    drop(eval);
    assert_eq!(
        fs::read_dir(&empty_dir).expect("read temp directory").count(),
        0
    );

    env::set_current_dir(previous_cwd).expect("restore current directory");
    let _ = fs::remove_dir_all(&empty_dir);
}
