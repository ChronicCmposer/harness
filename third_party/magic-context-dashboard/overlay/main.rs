use magic_context_dashboard_lib::serve;

const USAGE: &str = "usage: magic-context-dashboard --serve [--host <addr>] [<port>] [--allow-remote]";

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    match argv.get(1).map(String::as_str) {
        Some("--help") => {
            println!("{USAGE}");
            return;
        }
        Some("--version") => {
            println!("magic-context-dashboard {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        _ => {}
    }
    match serve::parse_serve_args(&argv) {
        Ok(Some(options)) => serve::run(options),
        Ok(None) => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(2);
        }
    }
}
