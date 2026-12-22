use std::time::Duration;

use python_eval::{PythonEval, PythonEvalConfig, SUPPORTED_VERSION};
use serde_json::Value;

fn parse_result(content: &str) -> Value {
    serde_json::from_str(content)
        .unwrap_or_else(|error| panic!("result content must be JSON: {error}: {content}"))
}

#[test]
fn timeout_and_poison() {
    let config = PythonEvalConfig::new(Duration::from_millis(100), 16 * 1024);
    let eval = PythonEval::new(config).expect("initialize python_eval");

    let timed_out = eval.execute(SUPPORTED_VERSION, "while True:\n    pass\n");
    assert!(timed_out.is_error);
    let value = parse_result(&timed_out.content);
    assert_eq!(value["ok"], false);
    assert_eq!(value["timed_out"], true);
    assert_eq!(value["exception"]["type"], "TimeoutError");
    assert!(
        value["exception"]["message"]
            .as_str()
            .expect("message")
            .contains("timed out")
    );
    assert!(!eval.is_poisoned());

    let recovered = eval.execute(SUPPORTED_VERSION, "1 + 1\n");
    assert!(!recovered.is_error);
    let value = parse_result(&recovered.content);
    assert_eq!(value["ok"], true);
    assert_eq!(value["result"], "2");

    let blocked = eval.execute(SUPPORTED_VERSION, "import time\ntime.sleep(0.8)\n");
    assert!(blocked.is_error);
    assert!(!blocked.content.starts_with('{'));
    assert!(blocked.content.contains("poisoned"));
    assert!(eval.is_poisoned());

    let after_poison = eval.execute(SUPPORTED_VERSION, "1 + 1\n");
    assert!(after_poison.is_error);
    assert!(!after_poison.content.starts_with('{'));
    assert!(after_poison.content.contains("poisoned"));
    assert!(eval.is_poisoned());
}
