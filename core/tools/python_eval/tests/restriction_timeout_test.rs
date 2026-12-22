use std::time::Duration;

use python_eval::{PythonEval, PythonEvalConfig, SUPPORTED_VERSION};
use serde_json::Value;

fn parse_result(content: &str) -> Value {
    serde_json::from_str(content)
        .unwrap_or_else(|error| panic!("result content must be JSON: {error}: {content}"))
}

fn expect_ok(eval: &PythonEval, code: &str) -> Value {
    let result = eval.execute(SUPPORTED_VERSION, code);
    assert!(!result.is_error, "expected ok result: {}", result.content);
    parse_result(&result.content)
}

#[test]
fn restriction_timeout_hardening() {
    let config = PythonEvalConfig::new(Duration::from_millis(150), 16 * 1024);
    let eval = PythonEval::new(config).expect("initialize python_eval");

    let removal = expect_ok(
        &eval,
        concat!(
            "import logging\n",
            "issues = []\n",
            "try:\n",
            "    logging.sys.settrace(None)\n",
            "    issues.append('settrace-allowed')\n",
            "except PermissionError:\n",
            "    pass\n",
            "except BaseException as exc:\n",
            "    issues.append(type(exc).__name__ + ':' + str(exc))\n",
            "try:\n",
            "    logging.sys.monitoring.register_callback(4, logging.sys.monitoring.events.LINE, lambda *args: None)\n",
            "    issues.append('monitor-allowed')\n",
            "except PermissionError:\n",
            "    pass\n",
            "except BaseException as exc:\n",
            "    issues.append(type(exc).__name__ + ':' + str(exc))\n",
            "issues\n",
        ),
    );
    assert_eq!(removal["result"], "[]");

    let removal_loop = eval.execute(
        SUPPORTED_VERSION,
        concat!(
            "import logging\n",
            "try:\n",
            "    logging.sys.settrace(None)\n",
            "except BaseException:\n",
            "    pass\n",
            "try:\n",
            "    logging.sys.monitoring.register_callback(4, logging.sys.monitoring.events.LINE, lambda *args: None)\n",
            "except BaseException:\n",
            "    pass\n",
            "while True:\n",
            "    pass\n",
        ),
    );
    assert!(removal_loop.is_error, "{}", removal_loop.content);
    assert!(removal_loop.content.starts_with('{'), "{}", removal_loop.content);
    let value = parse_result(&removal_loop.content);
    assert_eq!(value["ok"], false);
    assert_eq!(value["timed_out"], true);
    assert_eq!(value["exception"]["type"], "TimeoutError");
    assert!(
        value["exception"]["message"]
            .as_str()
            .expect("message")
            .contains("timed out")
    );
    let traceback = value["exception"]["traceback"]
        .as_str()
        .expect("traceback");
    assert!(traceback.contains("<python_eval>"), "{traceback}");
    assert!(!traceback.contains("<python_eval_policy>"), "{traceback}");
    assert!(!traceback.contains("<python_eval_harness>"), "{traceback}");
    assert!(!eval.is_poisoned());

    let caught_timeout = eval.execute(
        SUPPORTED_VERSION,
        concat!(
            "try:\n",
            "    while True:\n",
            "        pass\n",
            "except TimeoutError:\n",
            "    42\n",
        ),
    );
    assert!(caught_timeout.is_error, "{}", caught_timeout.content);
    assert!(caught_timeout.content.starts_with('{'), "{}", caught_timeout.content);
    let value = parse_result(&caught_timeout.content);
    assert_eq!(value["ok"], false);
    assert_eq!(value["timed_out"], true);
    assert_eq!(value["exception"]["type"], "TimeoutError");
    assert!(!eval.is_poisoned());

    let caught_loop = eval.execute(
        SUPPORTED_VERSION,
        concat!(
            "count = 0\n",
            "while True:\n",
            "    try:\n",
            "        count += 1\n",
            "    except BaseException:\n",
            "        pass\n",
        ),
    );
    assert!(caught_loop.is_error, "{}", caught_loop.content);
    assert!(caught_loop.content.starts_with('{'), "{}", caught_loop.content);
    let value = parse_result(&caught_loop.content);
    assert_eq!(value["ok"], false);
    assert_eq!(value["timed_out"], true);
    assert_eq!(value["exception"]["type"], "TimeoutError");
    assert!(!eval.is_poisoned());

    let recovered = expect_ok(&eval, "1 + 1\n");
    assert_eq!(recovered["ok"], true);
    assert_eq!(recovered["result"], "2");
    assert!(!eval.is_poisoned());
}
