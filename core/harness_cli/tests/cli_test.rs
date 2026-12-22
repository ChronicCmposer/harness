use std::path::PathBuf;

use harness_cli_core::cli::{CliCommand, parse, run_with_session};
use harness_cli_core::{COMMIT, USAGE, VERSION};

fn run(args: &[String], out: &mut dyn std::io::Write, err: &mut dyn std::io::Write) -> u8 {
    run_with_session(args, out, err, |_| panic!("session runtime must not run"))
}

fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

#[test]
fn version_prints_exact_format() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(&args(&["--version"]), &mut out, &mut err);
    assert_eq!(code, 0);
    assert_eq!(
        String::from_utf8(out).expect("utf8 stdout"),
        format!("harness-cli {VERSION} ({COMMIT})\n")
    );
    assert!(err.is_empty());
}

#[test]
fn build_info_constants_are_present() {
    assert!(!VERSION.is_empty());
    assert_eq!(COMMIT.len(), 40);
    assert!(COMMIT.bytes().all(|byte| byte.is_ascii_hexdigit()));
}

#[test]
fn help_prints_usage_and_options() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(&args(&["--help"]), &mut out, &mut err);
    assert_eq!(code, 0);
    let output = String::from_utf8(out).expect("utf8 stdout");
    assert!(output.contains(USAGE));
    assert!(output.contains("usage: harness-cli"));
    assert!(output.contains("--version"));
    assert!(output.contains("--config"));
    assert!(err.is_empty());
}

#[test]
fn unknown_argument_prints_usage_to_stderr_and_exits_2() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(&args(&["--nope"]), &mut out, &mut err);
    assert_eq!(code, 2);
    assert!(out.is_empty());
    let error = String::from_utf8(err).expect("utf8 stderr");
    assert!(error.contains("usage: harness-cli"));
    assert!(error.contains("--nope"));
}

#[test]
fn extra_arguments_exit_2() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(&args(&["--help", "--version"]), &mut out, &mut err);
    assert_eq!(code, 2);
    assert!(out.is_empty());
    assert!(String::from_utf8(err).expect("utf8 stderr").contains("usage: harness-cli"));
}

#[test]
fn config_without_path_exits_2() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(&args(&["--config"]), &mut out, &mut err);
    assert_eq!(code, 2);
    assert!(out.is_empty());
    let error = String::from_utf8(err).expect("utf8 stderr");
    assert!(error.contains("--config requires a path"));
    assert!(error.contains("usage: harness-cli"));
}

#[test]
fn config_with_empty_path_exits_2() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(&args(&["--config", ""]), &mut out, &mut err);
    assert_eq!(code, 2);
    assert!(out.is_empty());
    assert!(String::from_utf8(err).expect("utf8 stderr").contains("usage: harness-cli"));
}

#[test]
fn config_with_flag_like_path_exits_2() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(&args(&["--config", "--help"]), &mut out, &mut err);
    assert_eq!(code, 2);
    assert!(out.is_empty());
    let error = String::from_utf8(err).expect("utf8 stderr");
    assert!(error.contains("--config requires a path"));
    assert!(error.contains("usage: harness-cli"));
}

#[test]
fn config_with_extra_arguments_exits_2() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(&args(&["--config", "a.json", "extra"]), &mut out, &mut err);
    assert_eq!(code, 2);
    assert!(out.is_empty());
    assert!(String::from_utf8(err).expect("utf8 stderr").contains("usage: harness-cli"));
}

#[test]
fn session_command_without_config_path_uses_default() {
    assert!(matches!(parse(&[]), CliCommand::Session(None)));
}

#[test]
fn session_command_accepts_config_path_override() {
    match parse(&args(&["--config", "/tmp/custom.json"])) {
        CliCommand::Session(Some(path)) => {
            assert_eq!(path, PathBuf::from("/tmp/custom.json"))
        }
        _ => panic!("expected session command with config path"),
    }
}
