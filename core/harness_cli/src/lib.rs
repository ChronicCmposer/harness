pub use framework_session::{input, keys, render, stats, theme};
pub use harness_cli_core::{COMMIT, VERSION, config, editor, signal};
pub use harness_cli_session::session;

pub mod cli {
    use std::io::Write;
    use std::path::Path;

    pub use harness_cli_core::cli::{CliCommand, USAGE, parse};

    pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
        harness_cli_core::cli::run_with_session(args, out, err, run_session)
    }

    pub fn run_main(args: &[String]) -> u8 {
        harness_cli_core::cli::run_main_with_session(args, run_session)
    }

    fn run_session(path: Option<&Path>) -> u8 {
        crate::session::run_cli(path)
    }
}

pub use cli::{USAGE, run, run_main};
