use std::fs;
use std::thread;
use std::time::Duration;

use python_eval::{PythonEval, PythonEvalConfig, SUPPORTED_VERSION};
use serde_json::Value;

fn parse_result(content: &str) -> Value {
    serde_json::from_str(content).expect("result content must be JSON")
}

fn assert_send_sync<T: Send + Sync>() {}

fn has_memfd() -> bool {
    let entries = match fs::read_dir("/proc/self/fd") {
        Ok(entries) => entries,
        Err(_) => return false,
    };
    for entry in entries.flatten() {
        if let Ok(target) = fs::read_link(entry.path()) {
            if target.to_string_lossy().contains("python_eval_stdlib") {
                return true;
            }
        }
    }
    false
}

fn has_worker_thread() -> bool {
    let tasks = match fs::read_dir("/proc/self/task") {
        Ok(tasks) => tasks,
        Err(_) => return false,
    };
    for task in tasks.flatten() {
        let comm = task.path().join("comm");
        if let Ok(name) = fs::read_to_string(comm) {
            if name.trim() == "python-eval" {
                return true;
            }
        }
    }
    false
}

fn wait_until(mut condition: impl FnMut() -> bool) -> bool {
    for _ in 0..200 {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    condition()
}

#[test]
fn serialized_calls_and_shutdown() {
    assert_send_sync::<PythonEval>();

    let eval = PythonEval::new(PythonEvalConfig::default()).expect("initialize python_eval");
    assert!(!eval.parallel_safe());
    assert!(has_memfd());
    assert!(has_worker_thread());

    let results = std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for worker in 0..4 {
            let eval = &eval;
            handles.push(scope.spawn(move || {
                let mut values = Vec::new();
                for iteration in 0..3 {
                    let code = format!(
                        "import time\ntime.sleep(0.002)\n{worker} * 10 + {iteration}\n"
                    );
                    let result = eval.execute(SUPPORTED_VERSION, &code);
                    values.push((result.is_error, result.content));
                }
                values
            }));
        }
        handles
            .into_iter()
            .map(|handle| handle.join().expect("worker thread"))
            .collect::<Vec<_>>()
    });

    for (worker, values) in results.into_iter().enumerate() {
        assert_eq!(values.len(), 3);
        for (iteration, (is_error, content)) in values.into_iter().enumerate() {
            assert!(!is_error);
            let value = parse_result(&content);
            assert_eq!(value["ok"], true);
            let expected = (worker * 10 + iteration).to_string();
            assert_eq!(value["result"], expected);
        }
    }

    drop(eval);

    assert!(!has_memfd());
    assert!(wait_until(|| !has_worker_thread()));
}
