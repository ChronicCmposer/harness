use cli::Cli;
use deploy_api::{
    init_logging, log_debug, log_error, log_info, registered_checks, DeployContext, LogLevel,
    Logger,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print!("{}", cli::USAGE);
        return;
    }
    let logger = Logger::new();
    let cli = match Cli::from_args(args) {
        Ok(cli) => cli,
        Err(error) => {
            init_logging(LogLevel::Info);
            log_error!(logger, "{error}");
            std::process::exit(1);
        }
    };
    init_logging(cli.log_level);
    if let Err(error) = run(&cli, &logger) {
        log_error!(logger, "{error}");
        std::process::exit(1);
    }
}

fn run(cli: &Cli, logger: &Logger) -> Result<(), String> {
    let context = DeployContext::new(
        cli.deployment_root.clone(),
        cli.plugin_dir.clone(),
        cli.config_dir.clone(),
        cli.data_dir.clone(),
    );
    log_debug!(
        logger,
        "deployment_root={} plugin_dir={} config_dir={} merge_tool={:?}",
        context.deployment_root().display(),
        context.plugin_dir().display(),
        context.config_dir().display(),
        cli.merge_tool
    );

    let summary = pipeline::stage_deployment(cli, logger)?;
    let checks = registered_checks();
    pipeline::run_checks(&checks, &context, logger)?;
    let credential_keys = credentials::create_encrypted_credential(
        &cli.credential_file,
        &cli.systemd_creds,
        |name| std::env::var(name).ok(),
        logger,
    )?;
    credentials::ensure_password_credential(
        &cli.password_credential_file,
        &cli.systemd_creds,
        cli.rotate_password,
        logger,
    )?;
    log_info!(
        logger,
        "deploy complete: {} plugin(s) staged, {} check(s) passed, credential keys: {}",
        summary.plugin_count,
        checks.len(),
        credential_keys.join(", ")
    );
    if let Some(guidance) = pipeline::render_guidance(&summary.staged_units) {
        print!("{guidance}");
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }
    Ok(())
}
