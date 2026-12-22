use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::{COMMIT, VERSION};

pub const USAGE: &str = "usage: harness-cli [--help | --version | --config <path>]";

pub enum CliCommand {
    Help,
    Version,
    Session(Option<PathBuf>),
    Error(String),
}

pub fn parse(args: &[String]) -> CliCommand {
    match args {
        [] => CliCommand::Session(None),
        [flag] if flag == "--help" => CliCommand::Help,
        [flag] if flag == "--version" => CliCommand::Version,
        [flag] if flag == "--config" => {
            CliCommand::Error("--config requires a path".to_owned())
        }
        [flag, path] if flag == "--config" => {
            if path.is_empty() || path.starts_with("--") {
                CliCommand::Error("--config requires a path".to_owned())
            } else {
                CliCommand::Session(Some(PathBuf::from(path)))
            }
        }
        [flag] => CliCommand::Error(format!("unknown argument: {flag}")),
        _ => CliCommand::Error("unexpected extra arguments".to_owned()),
    }
}

fn write_help(out: &mut dyn Write) {
    let _ = writeln!(out, "{USAGE}");
    let _ = writeln!(out);
    let _ = writeln!(out, "Harness command-line client.");
    let _ = writeln!(out);
    let _ = writeln!(out, "Options:");
    let _ = writeln!(out, "  --help           Show this help.");
    let _ = writeln!(out, "  --version        Show version and commit.");
    let _ = writeln!(out, "  --config <path>  Use the given config file.");
}

fn write_usage_error(err: &mut dyn Write, message: &str) -> u8 {
    let _ = writeln!(err, "harness-cli: {message}");
    let _ = writeln!(err, "{USAGE}");
    2
}

pub fn run_with_session<F>(
    args: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
    session: F,
) -> u8
where
    F: FnOnce(Option<&Path>) -> u8,
{
    match parse(args) {
        CliCommand::Help => {
            write_help(out);
            0
        }
        CliCommand::Version => {
            let _ = writeln!(out, "harness-cli {VERSION} ({COMMIT})");
            0
        }
        CliCommand::Error(message) => write_usage_error(err, &message),
        CliCommand::Session(path) => session(path.as_deref()),
    }
}

pub fn run_main_with_session<F>(args: &[String], session: F) -> u8
where
    F: FnOnce(Option<&Path>) -> u8,
{
    match parse(args) {
        CliCommand::Help => {
            let stdout = io::stdout();
            let mut out = stdout.lock();
            write_help(&mut out);
            let _ = out.flush();
            0
        }
        CliCommand::Version => {
            let stdout = io::stdout();
            let mut out = stdout.lock();
            let _ = writeln!(out, "harness-cli {VERSION} ({COMMIT})");
            let _ = out.flush();
            0
        }
        CliCommand::Error(message) => {
            let stderr = io::stderr();
            let mut err = stderr.lock();
            let code = write_usage_error(&mut err, &message);
            let _ = err.flush();
            code
        }
        CliCommand::Session(path) => session(path.as_deref()),
    }
}
