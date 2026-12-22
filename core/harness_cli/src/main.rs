use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = harness_cli::run_main(&args);
    let _ = io::stdout().flush();
    let _ = io::stderr().flush();
    ExitCode::from(code)
}
