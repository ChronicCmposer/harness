use std::time::Duration;

use python_eval_config::{
    DEFAULT_OUTPUT_CAP_BYTES, DEFAULT_STDOUT_TRUNCATION_BYTES, DEFAULT_TIMEOUT, PythonEvalConfig,
    SUPPORTED_VERSION,
};

#[test]
fn defaults_and_constructor_preserve_values() {
    assert_eq!(SUPPORTED_VERSION, "3.15.2");
    assert_eq!(DEFAULT_TIMEOUT, Duration::from_secs(5));
    assert_eq!(DEFAULT_OUTPUT_CAP_BYTES, 16 * 1024);
    assert_eq!(DEFAULT_STDOUT_TRUNCATION_BYTES, 256);

    let defaults = PythonEvalConfig::default();
    assert_eq!(
        defaults,
        PythonEvalConfig::new(Duration::from_secs(5), 16 * 1024)
    );

    let config = PythonEvalConfig::new(Duration::from_millis(150), 64);
    assert_eq!(config.timeout, Duration::from_millis(150));
    assert_eq!(config.output_cap_bytes, 64);
    assert_eq!(config.stdout_truncation_bytes, 256);

    let custom = config.with_stdout_truncation_bytes(32);
    assert_eq!(custom.timeout, Duration::from_millis(150));
    assert_eq!(custom.output_cap_bytes, 64);
    assert_eq!(custom.stdout_truncation_bytes, 32);
}

#[test]
fn validate_accepts_positive_limits_and_rejects_zero() {
    assert!(PythonEvalConfig::default().validate().is_ok());
    assert!(
        PythonEvalConfig::new(Duration::from_millis(1), 1)
            .validate()
            .is_ok()
    );

    assert_eq!(
        PythonEvalConfig::new(Duration::ZERO, 16 * 1024)
            .validate()
            .expect_err("zero timeout must fail"),
        "timeout must be greater than zero"
    );
    assert_eq!(
        PythonEvalConfig::new(Duration::from_secs(1), 0)
            .validate()
            .expect_err("zero output cap must fail"),
        "output_cap_bytes must be greater than zero"
    );
    assert_eq!(
        PythonEvalConfig::new(Duration::ZERO, 0)
            .validate()
            .expect_err("zero limits must fail on timeout first"),
        "timeout must be greater than zero"
    );
    assert_eq!(
        PythonEvalConfig::new(Duration::from_secs(1), 16 * 1024)
            .with_stdout_truncation_bytes(0)
            .validate()
            .expect_err("zero stdout truncation must fail"),
        "stdout_truncation_bytes must be greater than zero"
    );
}
