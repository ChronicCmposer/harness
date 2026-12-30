use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use framework::{
    CancellationToken, TOOL_OUTPUT_ELISION_MARKER, Tool, ToolRegistry, tool_definition,
};
use python_eval::{PythonEval, PythonEvalConfig, PythonEvalTool, SUPPORTED_VERSION};
use serde_json::{Value, json};

fn parse_envelope(content: &str) -> Value {
    serde_json::from_str(content)
        .unwrap_or_else(|error| panic!("expected JSON result envelope: {error}: {content}"))
}

fn new_tool() -> PythonEvalTool {
    PythonEvalTool::new(PythonEvalConfig::default()).expect("initialize python_eval tool")
}

fn work_path(name: &str) -> PathBuf {
    let base = env::var_os("TEST_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join(format!("python_eval_cancel_{}", std::process::id()));
    fs::create_dir_all(&base).expect("create work directory");
    let path = base.join(name);
    let _ = fs::remove_file(&path);
    path
}

fn wait_for_path(path: &Path) -> bool {
    for _ in 0..1000 {
        if path.exists() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    path.exists()
}

fn marker_code(path: &Path, body: &str) -> String {
    let literal = serde_json::to_string(&path.to_string_lossy()).expect("encode marker path");
    format!("from pathlib import Path\nPath({literal}).write_text('ready')\n{body}")
}

fn version_tuple_repr() -> String {
    format!(
        "({})",
        SUPPORTED_VERSION
            .split('.')
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn spawn_cancel_on_marker(
    path: PathBuf,
    cancellation: CancellationToken,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        assert!(wait_for_path(&path), "marker file was not written");
        cancellation.cancel();
    })
}

fn check_metadata_and_schema() {
    let tool = new_tool();
    let dynamic: &dyn Tool = &tool;
    assert_eq!(dynamic.name(), "python_eval");
    assert!(!dynamic.parallel_safe());
    assert_eq!(
        tool_definition(dynamic),
        json!({
            "type": "function",
            "function": {
                "name": "python_eval",
                "description": dynamic.description(),
                "parameters": dynamic.parameters(),
            }
        })
    );

    let parameters = dynamic.parameters();
    assert_eq!(parameters["type"], "object");
    assert_eq!(parameters["required"], json!(["version", "code"]));
    assert_eq!(parameters["additionalProperties"], false);
    let properties = parameters["properties"].as_object().expect("properties");
    let version = &properties["version"];
    assert_eq!(version["type"], "string");
    assert_eq!(version["enum"], json!([SUPPORTED_VERSION]));
    let version_description = version["description"]
        .as_str()
        .expect("version description");
    assert!(version_description.contains(SUPPORTED_VERSION));
    let code = &properties["code"];
    assert_eq!(code["type"], "string");
    let code_description = code["description"].as_str().expect("code description");
    assert!(code_description.contains("Python"));
    assert!(code_description.contains("module"));

    let description = dynamic.description();
    for phrase in [
        SUPPORTED_VERSION,
        "full module",
        "JSON result envelope",
        "5 second timeout",
        "16 KiB",
        "configurable truncation limit",
        "256 bytes by default",
        "Thread creation is disabled",
        "threading",
        "multiprocessing",
        "pickle",
        "ctypes",
        "sanitized",
        "embedded self-contained",
        "no external Python or stdlib files",
        "subprocess",
        "inherit the host uid, filesystem, network, and environment",
        "outside Python restrictions",
        "SOFT SANDBOX, NOT A SECURITY BOUNDARY",
        "in-process",
        "crash",
        "blocking C calls cannot be interrupted",
        "object-traversal",
    ] {
        assert!(
            description.contains(phrase),
            "description missing phrase: {phrase}"
        );
    }
}

fn check_config_validation() {
    let zero_timeout = PythonEvalTool::new(PythonEvalConfig::new(Duration::ZERO, 16 * 1024))
        .err()
        .expect("zero timeout must fail");
    assert!(zero_timeout.message().contains("timeout"));
    assert!(zero_timeout.message().contains("greater than zero"));

    let zero_cap = PythonEvalTool::new(PythonEvalConfig::new(Duration::from_secs(1), 0))
        .err()
        .expect("zero output cap must fail");
    assert!(zero_cap.message().contains("output_cap_bytes"));
    assert!(zero_cap.message().contains("greater than zero"));

    let zero_truncation = PythonEvalTool::new(
        PythonEvalConfig::new(Duration::from_secs(1), 16 * 1024)
            .with_stdout_truncation_bytes(0),
    )
    .err()
    .expect("zero stdout truncation must fail");
    assert!(zero_truncation.message().contains("stdout_truncation_bytes"));
    assert!(zero_truncation.message().contains("greater than zero"));

    let active = new_tool();
    let concurrent = PythonEvalTool::new(PythonEvalConfig::default())
        .err()
        .expect("second active interpreter must fail");
    assert!(concurrent.message().contains("already active"));
    assert!(!active.is_poisoned());
    drop(active);
    let recreated = new_tool();
    assert!(!recreated.is_poisoned());
}

fn check_argument_validation() {
    let tool = new_tool();

    let non_object = tool.execute(&json!("hello"));
    assert!(non_object.is_error);
    assert_eq!(
        non_object.content,
        "python_eval: arguments must be a JSON object"
    );

    let extra_argument = tool.execute(&json!({
        "version": SUPPORTED_VERSION,
        "code": "1 + 1",
        "extra": true
    }));
    assert!(extra_argument.is_error);
    assert!(!extra_argument.content.starts_with('{'));
    assert_eq!(
        extra_argument.content,
        "python_eval: unexpected argument 'extra'"
    );

    let missing_version = tool.execute(&json!({"code": "1 + 1"}));
    assert!(missing_version.is_error);
    assert!(!missing_version.content.starts_with('{'));
    assert_eq!(
        missing_version.content,
        format!(
            "python_eval: missing required argument 'version'. Arguments must include both 'version' and 'code', for example {{\"version\":\"{}\",\"code\":\"<python source>\"}}.",
            SUPPORTED_VERSION
        )
    );
    assert!(missing_version.content.contains("version"));
    assert!(missing_version.content.contains("code"));

    let numeric_version = tool.execute(&json!({"version": 3, "code": "1 + 1"}));
    assert!(numeric_version.is_error);
    assert!(!numeric_version.content.starts_with('{'));
    assert_eq!(
        numeric_version.content,
        format!(
            "python_eval: 'version' must be the string \"{}\". Include both required arguments, for example {{\"version\":\"{}\",\"code\":\"<python source>\"}}.",
            SUPPORTED_VERSION, SUPPORTED_VERSION
        )
    );
    assert!(numeric_version.content.contains("version"));
    assert!(numeric_version.content.contains("code"));

    let mismatch = tool.execute(&json!({"version": "3.14.0", "code": "1 + 1"}));
    assert!(mismatch.is_error);
    assert!(!mismatch.content.starts_with('{'));
    assert!(mismatch.content.contains("3.14.0"));
    assert!(
        mismatch
            .content
            .contains(&format!("supported version is {}", SUPPORTED_VERSION))
    );

    let missing_code = tool.execute(&json!({"version": SUPPORTED_VERSION}));
    assert!(missing_code.is_error);
    assert_eq!(missing_code.content, "python_eval: code must be a string");

    let numeric_code = tool.execute(&json!({"version": SUPPORTED_VERSION, "code": 5}));
    assert!(numeric_code.is_error);
    assert_eq!(numeric_code.content, "python_eval: code must be a string");

    drop(tool);
    let mut registry = ToolRegistry::new();
    registry
        .register(new_tool())
        .expect("register python_eval tool");
    assert_eq!(registry.names(), vec!["python_eval"]);
    let definition = &registry.definitions()[0];
    assert_eq!(definition["function"]["name"], "python_eval");
    assert_eq!(
        definition["function"]["parameters"]["properties"]["version"]["enum"],
        json!([SUPPORTED_VERSION])
    );
    let invalid_json = registry.execute_raw("python_eval", "{not json");
    assert!(invalid_json.is_error);
    assert!(
        invalid_json
            .content
            .starts_with("python_eval: invalid JSON arguments:")
    );
    let non_object_raw = registry.execute_raw("python_eval", "[1, 2]");
    assert!(non_object_raw.is_error);
    assert_eq!(
        non_object_raw.content,
        "python_eval: arguments must be a JSON object"
    );
}

fn check_execution_and_envelope() {
    let tool = new_tool();

    let success = tool.execute(&json!({
        "version": SUPPORTED_VERSION,
        "code": concat!(
            "import math, json\n",
            "def square(value):\n",
            "    return value * value\n",
            "total = square(3) + int(math.sqrt(16))\n",
            "print('out')\n",
            "print(json.dumps({'total': total}))\n",
            "total\n"
        )
    }));
    assert!(!success.is_error, "{}", success.content);
    let value = parse_envelope(&success.content);
    assert_eq!(value["ok"], true);
    assert_eq!(value["result"], "13");
    assert_eq!(value["stdout"], "out\n{\"total\": 13}\n");
    assert_eq!(value["stderr"], "");
    assert_eq!(value["exception"], Value::Null);
    assert_eq!(value["truncated"], json!({"stdout": false, "stderr": false}));
    assert_eq!(value["timed_out"], false);

    let version_discovery = tool.execute(&json!({
        "version": SUPPORTED_VERSION,
        "code": "import sys\nsys.version_info[:3]\n"
    }));
    assert!(!version_discovery.is_error, "{}", version_discovery.content);
    let value = parse_envelope(&version_discovery.content);
    assert_eq!(value["result"], version_tuple_repr());

    let compile_error = tool.execute(&json!({
        "version": SUPPORTED_VERSION,
        "code": "def broken(:\n"
    }));
    assert!(compile_error.is_error);
    let value = parse_envelope(&compile_error.content);
    assert_eq!(value["ok"], false);
    assert_eq!(value["result"], Value::Null);
    assert_eq!(value["exception"]["type"], "SyntaxError");
    let traceback = value["exception"]["traceback"]
        .as_str()
        .expect("traceback");
    assert!(traceback.contains("<python_eval>"));
    assert!(!traceback.contains("<python_eval_harness>"));
    assert!(!traceback.contains("<python_eval_policy>"));

    let runtime_error = tool.execute(&json!({
        "version": SUPPORTED_VERSION,
        "code": "raise ValueError('boom')\n"
    }));
    assert!(runtime_error.is_error);
    let value = parse_envelope(&runtime_error.content);
    assert_eq!(value["ok"], false);
    assert_eq!(value["exception"]["type"], "ValueError");
    assert_eq!(value["exception"]["message"], "boom");

    drop(tool);
    let capped = PythonEvalTool::new(PythonEvalConfig::new(Duration::from_secs(5), 64))
        .expect("initialize capped tool");
    let truncated = capped.execute(&json!({
        "version": SUPPORTED_VERSION,
        "code": "import warnings\nprint('a' * 200)\nwarnings.warn('b')\n'a' * 200\n"
    }));
    assert!(!truncated.is_error, "{}", truncated.content);
    let value = parse_envelope(&truncated.content);
    assert_eq!(value["ok"], true);
    assert_eq!(value["truncated"]["stdout"], true);
    assert_eq!(value["truncated"]["stderr"], false);
    let stdout = value["stdout"].as_str().expect("stdout");
    assert!(stdout.contains(TOOL_OUTPUT_ELISION_MARKER));
    assert!(stdout.len() <= 64);
    let result = value["result"].as_str().expect("result");
    assert!(result.contains(TOOL_OUTPUT_ELISION_MARKER));
    assert!(result.len() <= 64);
}

fn check_restrictions_and_subprocess() {
    let base = env::var_os("TEST_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir);
    let work = base.join(format!("python_eval_tool_{}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).expect("create work directory");
    let env_path = work.join("secret.env");
    fs::write(&env_path, "SECRET=1").expect("write env file");

    unsafe { env::set_var("HARNESS_TOOL_SECRET_TOKEN", "hidden") };
    unsafe { env::set_var("HARNESS_TOOL_VISIBLE", "shown") };

    let tool = new_tool();

    let denied = tool.execute(&json!({
        "version": SUPPORTED_VERSION,
        "code": concat!(
            "issues = []\n",
            "for name in ('pickle', 'shelve', 'pickletools', 'marshal', 'multiprocessing', 'ctypes', 'zipimport', 'threading', 'http.server'):\n",
            "    try:\n",
            "        __import__(name)\n",
            "        issues.append((name, 'allowed'))\n",
            "    except ImportError as exc:\n",
            "        if name not in str(exc):\n",
            "            issues.append((name, 'message', str(exc)))\n",
            "import logging\n",
            "try:\n",
            "    t = logging.threading.Thread(target=lambda: None)\n",
            "    t.start()\n",
            "    issues.append('thread-started')\n",
            "except PermissionError:\n",
            "    pass\n",
            "except BaseException as exc:\n",
            "    issues.append(type(exc).__name__)\n",
            "issues\n"
        )
    }));
    assert!(!denied.is_error, "{}", denied.content);
    let value = parse_envelope(&denied.content);
    assert_eq!(value["ok"], true);
    assert_eq!(value["result"], "[]");

    let env_probe = tool.execute(&json!({
        "version": SUPPORTED_VERSION,
        "code": concat!(
            "import os\n",
            "os.environ['HARNESS_TOOL_COPY'] = 'local'\n",
            "(\n",
            "    os.environ.get('HARNESS_TOOL_SECRET_TOKEN'),\n",
            "    os.environ.get('HARNESS_TOOL_VISIBLE'),\n",
            "    'HARNESS_TOOL_COPY' in os.environ,\n",
            ")\n"
        )
    }));
    assert!(!env_probe.is_error, "{}", env_probe.content);
    let value = parse_envelope(&env_probe.content);
    assert_eq!(value["result"], "(None, 'shown', True)");
    assert_eq!(
        env::var("HARNESS_TOOL_SECRET_TOKEN").ok().as_deref(),
        Some("hidden")
    );
    assert_eq!(
        env::var("HARNESS_TOOL_VISIBLE").ok().as_deref(),
        Some("shown")
    );
    assert!(env::var("HARNESS_TOOL_COPY").is_err());

    let env_path_literal =
        serde_json::to_string(&env_path.to_string_lossy()).expect("encode env path");
    let file_probe = tool.execute(&json!({
        "version": SUPPORTED_VERSION,
        "code": format!(
            concat!(
                "from pathlib import Path\n",
                "def probe():\n",
                "    try:\n",
                "        Path({}).read_text()\n",
                "        return 'read-allowed'\n",
                "    except PermissionError as exc:\n",
                "        return 'blocked' if 'blocked by python_eval' in str(exc) else str(exc)\n",
                "probe()\n"
            ),
            env_path_literal
        )
    }));
    assert!(!file_probe.is_error, "{}", file_probe.content);
    let value = parse_envelope(&file_probe.content);
    assert_eq!(value["result"], "'blocked'");

    let subprocess_probe = tool.execute(&json!({
        "version": SUPPORTED_VERSION,
        "code": concat!(
            "import os, subprocess\n",
            "completed = subprocess.run(['/bin/sh', '-c', 'printf child-ok'], capture_output=True, text=True)\n",
            "popen_output = os.popen('/bin/echo os-ok').read().strip()\n",
            "(completed.returncode, completed.stdout, completed.stderr, popen_output)\n"
        )
    }));
    assert!(!subprocess_probe.is_error, "{}", subprocess_probe.content);
    let value = parse_envelope(&subprocess_probe.content);
    assert_eq!(value["result"], "(0, 'child-ok', '', 'os-ok')");

    let embedded = tool.execute(&json!({
        "version": SUPPORTED_VERSION,
        "code": "import json, sys\n(json.__file__, sys.version_info[:3])\n"
    }));
    assert!(!embedded.is_error, "{}", embedded.content);
    let value = parse_envelope(&embedded.content);
    let result = value["result"].as_str().expect("result");
    assert!(result.contains("/proc/self/fd/"), "{result}");
    assert!(result.contains(&version_tuple_repr()), "{result}");
    assert!(!result.contains("/usr/lib/python"), "{result}");
    assert!(!result.contains("site-packages"), "{result}");

    drop(tool);
    unsafe { env::remove_var("HARNESS_TOOL_SECRET_TOKEN") };
    unsafe { env::remove_var("HARNESS_TOOL_VISIBLE") };
    unsafe { env::remove_var("HARNESS_TOOL_COPY") };
    let _ = fs::remove_dir_all(&work);
}

fn check_timeout_and_poison() {
    let tool = PythonEvalTool::new(PythonEvalConfig::new(Duration::from_millis(100), 16 * 1024))
        .expect("initialize timeout tool");
    let timed_out = tool.execute(&json!({
        "version": SUPPORTED_VERSION,
        "code": "while True:\n    pass\n"
    }));
    assert!(timed_out.is_error);
    let value = parse_envelope(&timed_out.content);
    assert_eq!(value["ok"], false);
    assert_eq!(value["timed_out"], true);
    assert_eq!(value["exception"]["type"], "TimeoutError");
    assert!(!tool.is_poisoned());

    let recovered = tool.execute(&json!({"version": SUPPORTED_VERSION, "code": "1 + 1\n"}));
    assert!(!recovered.is_error, "{}", recovered.content);
    let value = parse_envelope(&recovered.content);
    assert_eq!(value["result"], "2");
    assert!(!tool.is_poisoned());

    let blocked = tool.execute(&json!({
        "version": SUPPORTED_VERSION,
        "code": "import time\ntime.sleep(0.8)\n"
    }));
    assert!(blocked.is_error);
    assert!(!blocked.content.starts_with('{'));
    assert!(blocked.content.contains("poisoned"));
    assert!(tool.is_poisoned());

    let after_poison = tool.execute(&json!({"version": SUPPORTED_VERSION, "code": "1 + 1\n"}));
    assert!(after_poison.is_error);
    assert!(!after_poison.content.starts_with('{'));
    assert!(after_poison.content.contains("poisoned"));
    assert!(tool.is_poisoned());
}

fn check_cancellation() {
    let eval = PythonEval::new(PythonEvalConfig::default()).expect("initialize python_eval");
    let pre = CancellationToken::new();
    pre.cancel();
    let result = eval.execute_cancellable(SUPPORTED_VERSION, "1 / 0\n", &pre);
    assert!(result.is_error);
    let value = parse_envelope(&result.content);
    assert_eq!(value["ok"], false);
    assert_eq!(value["cancelled"], true);
    assert_eq!(value["timed_out"], false);
    assert_eq!(value["exception"]["type"], "CancelledError");
    assert_eq!(value["exception"]["message"], "python_eval cancelled");
    assert!(!eval.is_poisoned());

    let normal = eval.execute(SUPPORTED_VERSION, "1 + 1\n");
    assert!(!normal.is_error, "{}", normal.content);
    let value = parse_envelope(&normal.content);
    assert_eq!(value["ok"], true);
    assert_eq!(value["result"], "2");
    assert_eq!(value["cancelled"], false);
    assert!(!eval.is_poisoned());

    let marker = work_path("loop_ready");
    let code = marker_code(&marker, "while True:\n    pass\n");
    let cancellation = CancellationToken::new();
    let canceller = spawn_cancel_on_marker(marker.clone(), cancellation.clone());
    let started = Instant::now();
    let result = eval.execute_cancellable(SUPPORTED_VERSION, &code, &cancellation);
    let elapsed = started.elapsed();
    canceller.join().expect("cancellation thread");
    assert!(result.is_error);
    assert!(elapsed < Duration::from_secs(3), "took {elapsed:?}");
    let value = parse_envelope(&result.content);
    assert_eq!(value["ok"], false);
    assert_eq!(value["cancelled"], true);
    assert_eq!(value["timed_out"], false);
    assert_eq!(value["exception"]["type"], "CancelledError");
    assert!(!eval.is_poisoned());

    let recovered = eval.execute(SUPPORTED_VERSION, "2 + 3\n");
    assert!(!recovered.is_error, "{}", recovered.content);
    let value = parse_envelope(&recovered.content);
    assert_eq!(value["ok"], true);
    assert_eq!(value["result"], "5");
    assert!(!eval.is_poisoned());
    let _ = fs::remove_file(&marker);

    let caught_marker = work_path("caught_ready");
    let caught_code = marker_code(
        &caught_marker,
        concat!(
            "count = 0\n",
            "while True:\n",
            "    try:\n",
            "        count += 1\n",
            "    except BaseException:\n",
            "        pass\n"
        ),
    );
    let cancellation = CancellationToken::new();
    let canceller = spawn_cancel_on_marker(caught_marker.clone(), cancellation.clone());
    let started = Instant::now();
    let result = eval.execute_cancellable(SUPPORTED_VERSION, &caught_code, &cancellation);
    let elapsed = started.elapsed();
    canceller.join().expect("cancellation thread");
    assert!(result.is_error);
    assert!(elapsed < Duration::from_secs(3), "took {elapsed:?}");
    let value = parse_envelope(&result.content);
    assert_eq!(value["cancelled"], true);
    assert_eq!(value["timed_out"], false);
    assert_eq!(value["exception"]["type"], "CancelledError");
    assert!(!eval.is_poisoned());
    let _ = fs::remove_file(&caught_marker);
    drop(eval);

    let timeout_eval = PythonEval::new(PythonEvalConfig::new(
        Duration::from_millis(100),
        16 * 1024,
    ))
    .expect("initialize timeout python_eval");
    let token = CancellationToken::new();
    let timed_out = timeout_eval.execute_cancellable(
        SUPPORTED_VERSION,
        "while True:\n    pass\n",
        &token,
    );
    assert!(timed_out.is_error);
    let value = parse_envelope(&timed_out.content);
    assert_eq!(value["ok"], false);
    assert_eq!(value["timed_out"], true);
    assert_eq!(value["cancelled"], false);
    assert_eq!(value["exception"]["type"], "TimeoutError");
    assert!(!timeout_eval.is_poisoned());
    drop(timeout_eval);

    let tool = new_tool();
    let arguments = json!({"version": SUPPORTED_VERSION, "code": "1 + 1\n"});
    let result = tool.execute_cancellable(&arguments, &pre);
    assert!(result.is_error);
    let value = parse_envelope(&result.content);
    assert_eq!(value["cancelled"], true);
    assert_eq!(value["exception"]["type"], "CancelledError");

    let marker = work_path("tool_ready");
    let arguments = json!({
        "version": SUPPORTED_VERSION,
        "code": marker_code(&marker, "while True:\n    pass\n")
    });
    let cancellation = CancellationToken::new();
    let canceller = spawn_cancel_on_marker(marker.clone(), cancellation.clone());
    let started = Instant::now();
    let result = tool.execute_cancellable(&arguments, &cancellation);
    let elapsed = started.elapsed();
    canceller.join().expect("cancellation thread");
    assert!(result.is_error);
    assert!(elapsed < Duration::from_secs(3), "took {elapsed:?}");
    let value = parse_envelope(&result.content);
    assert_eq!(value["cancelled"], true);
    assert_eq!(value["timed_out"], false);
    assert!(!tool.is_poisoned());

    let after = tool.execute(&json!({"version": SUPPORTED_VERSION, "code": "7 + 8\n"}));
    assert!(!after.is_error);
    let value = parse_envelope(&after.content);
    assert_eq!(value["result"], "15");
    let _ = fs::remove_file(&marker);
}

#[test]
fn tool_contract() {
    check_metadata_and_schema();
    check_config_validation();
    check_argument_validation();
    check_execution_and_envelope();
    check_restrictions_and_subprocess();
    check_timeout_and_poison();
    check_cancellation();
}
