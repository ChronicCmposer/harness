use std::io::{self, Write};
use std::path::{Path, PathBuf};

use framework::{BuildInfo, ToolRegistry};
use framework_session::input::LineInput;
use framework_session::session::{
    AllowAllPolicy, SessionOptions, SessionRequest, run_session, run_session_process_io,
};
use framework_session::signal::Shutdown;
use python_eval::PythonEvalTool;
use serde_json::json;

use harness_cli_core::config::{self, Config};
use harness_cli_core::{COMMIT, VERSION};

pub const PROGRAM_LABEL: &str = "harness-cli";

fn write_failure<E: Write>(err: &mut E, message: &str) -> u8 {
    let _ = writeln!(err, "{PROGRAM_LABEL}: {message}");
    let _ = err.flush();
    1
}

fn build_request(config: &Config, config_path: Option<PathBuf>) -> Result<SessionRequest, String> {
    let mut registry = ToolRegistry::new();
    let python = PythonEvalTool::new(config.python_eval_config())
        .map_err(|error| format!("python_eval tool: {error}"))?;
    registry
        .register(python)
        .map_err(|error| format!("register python_eval: {error}"))?;
    let build_info_json = json!({"version": VERSION, "commit": COMMIT}).to_string();
    let mut build_info = BuildInfo::parse_json(&build_info_json)
        .map_err(|error| format!("build info: {error}"))?;
    if let Some(config_path) = config_path {
        build_info = build_info.with_config_path(config_path.to_string_lossy().into_owned());
    }
    Ok(SessionRequest::new(
        config.common_config(),
        registry,
        AllowAllPolicy,
        "",
        PROGRAM_LABEL,
    )
    .with_build_info(build_info))
}

pub fn run_host_session<R, W, E>(
    config: Config,
    config_path: Option<PathBuf>,
    input: &mut R,
    out: W,
    err: &mut E,
    options: SessionOptions,
) -> u8
where
    R: LineInput + ?Sized,
    W: Write + 'static,
    E: Write,
{
    let config = match config.validate() {
        Ok(config) => config,
        Err(error) => return write_failure(err, &error.to_string()),
    };
    let request = match build_request(&config, config_path) {
        Ok(request) => request,
        Err(message) => return write_failure(err, &message),
    };
    run_session(request, input, out, err, options)
}

pub fn run_cli(config_path: Option<&Path>) -> u8 {
    let shutdown = match Shutdown::install() {
        Ok(shutdown) => shutdown,
        Err(error) => {
            let mut err = io::stderr();
            return write_failure(&mut err, &format!("install signal handlers: {error}"));
        }
    };
    let path = match config_path {
        Some(path) => path.to_path_buf(),
        None => match config::config_path() {
            Ok(path) => path,
            Err(error) => {
                let mut err = io::stderr();
                return write_failure(&mut err, error.message());
            }
        },
    };
    let mut err = io::stderr();
    let config_result = {
        let mut read_line = |secret: bool| config::read_line_from_stdin(secret);
        config::load_or_bootstrap_with(&path, &mut err, &mut read_line)
    };
    let config = match config_result {
        Ok(config) => config,
        Err(error) => return write_failure(&mut err, error.message()),
    };
    let absolute_config_path = match config::resolve_config_path(&path) {
        Ok(path) => path,
        Err(error) => return write_failure(&mut err, error.message()),
    };
    let config = match config.validate() {
        Ok(config) => config,
        Err(error) => return write_failure(&mut err, &error.to_string()),
    };
    let request = match build_request(&config, Some(absolute_config_path)) {
        Ok(request) => request,
        Err(message) => return write_failure(&mut err, &message),
    };
    run_session_process_io(request, SessionOptions::process(shutdown))
}
