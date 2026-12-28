use deploy_api::LogLevel;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cli {
    pub deployment_root: PathBuf,
    pub plugin_dir: PathBuf,
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub systemd_dir: PathBuf,
    pub bin_dir: PathBuf,
    pub nativelink_dir: PathBuf,
    pub credential_file: PathBuf,
    pub password_credential_file: PathBuf,
    pub rotate_password: bool,
    pub systemd_creds: String,
    pub log_level: LogLevel,
    pub merge_tool: Option<String>,
}

const DEFAULT_PLUGIN_DIR: &str = "/var/lib/opencode/plugins";
const DEFAULT_CONFIG_DIR: &str = "/var/lib/opencode/config";
const DEFAULT_DATA_DIR: &str = "/var/lib/opencode/data";
const DEFAULT_SYSTEMD_DIR: &str = "/etc/systemd/system";
const DEFAULT_BIN_DIR: &str = "/usr/local/bin";
const DEFAULT_NATIVELINK_DIR: &str = "/etc/nativelink";
const DEFAULT_CREDENTIAL_FILE: &str = "/etc/opencode/credentials/opencode.env.cred";
const DEFAULT_PASSWORD_CREDENTIAL_FILE: &str = "/etc/opencode/credentials/opencode-password.cred";
const DEFAULT_SYSTEMD_CREDS: &str = "systemd-creds";

pub const USAGE: &str = "\
Usage: deploy [OPTIONS]

Options:
  --deployment-root <PATH>   Deployment root (default: directory of the running binary, then cwd)
  --plugin-dir <PATH>        Plugin directory (default: /var/lib/opencode/plugins)
  --config-dir <PATH>        Config directory (default: /var/lib/opencode/config)
  --data-dir <PATH>          Host data directory (default: /var/lib/opencode/data)
  --systemd-dir <PATH>       Systemd unit directory (default: /etc/systemd/system)
  --bin-dir <PATH>           Binary install directory (default: /usr/local/bin)
  --nativelink-dir <PATH>    NativeLink config directory (default: /etc/nativelink)
  --credential-file <PATH>   Encrypted deploy credential file (default: /etc/opencode/credentials/opencode.env.cred)
  --password-credential-file <PATH>
                             Encrypted password credential file (default: /etc/opencode/credentials/opencode-password.cred)
  --rotate-password          Replace existing password credential (default: preserve existing credential)
  --systemd-creds <PATH>     systemd-creds executable (default: systemd-creds on PATH)
  --log-level <LEVEL>        trace|debug|info|warn|error (default: info, fallback DEPLOY_LOG_LEVEL)
  --merge-tool <TEMPLATE>    Merge command using {old}, {new}, and optional {merged} (fallback DEPLOY_MERGE_TOOL)
  --help                     Show this help
";

fn default_deployment_root() -> Result<PathBuf, String> {
    if let Ok(executable) = std::env::current_exe() {
        if let Some(parent) = executable.parent() {
            if !parent.as_os_str().is_empty() {
                return Ok(parent.to_path_buf());
            }
        }
    }
    std::env::current_dir().map_err(|error| format!("resolve current directory: {error}"))
}

impl Cli {
    pub fn from_args<I>(args: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = String>,
    {
        Self::from_args_with_env(args, |name| std::env::var(name).ok(), default_deployment_root)
    }

    pub fn from_args_with_env<I, F, D>(
        args: I,
        env: F,
        default_root: D,
    ) -> Result<Self, String>
    where
        I: IntoIterator<Item = String>,
        F: Fn(&str) -> Option<String>,
        D: FnOnce() -> Result<PathBuf, String>,
    {
        let mut deployment_root: Option<PathBuf> = None;
        let mut plugin_dir: Option<PathBuf> = None;
        let mut config_dir: Option<PathBuf> = None;
        let mut data_dir: Option<PathBuf> = None;
        let mut systemd_dir: Option<PathBuf> = None;
        let mut bin_dir: Option<PathBuf> = None;
        let mut nativelink_dir: Option<PathBuf> = None;
        let mut credential_file: Option<PathBuf> = None;
        let mut password_credential_file: Option<PathBuf> = None;
        let mut rotate_password = false;
        let mut systemd_creds: Option<String> = None;
        let mut log_level: Option<String> = None;
        let mut merge_tool: Option<String> = None;

        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let (flag, inline) = match arg.split_once('=') {
                Some((flag, value)) if flag.starts_with("--") => (flag.to_string(), Some(value.to_string())),
                _ => (arg.clone(), None),
            };
            let mut value_for = |flag: &str| -> Result<String, String> {
                if let Some(value) = inline.clone() {
                    return Ok(value);
                }
                args.next()
                    .ok_or_else(|| format!("missing value for {flag}"))
            };
            match flag.as_str() {
                "--deployment-root" => {
                    deployment_root = Some(PathBuf::from(value_for("--deployment-root")?));
                }
                "--plugin-dir" => {
                    plugin_dir = Some(PathBuf::from(value_for("--plugin-dir")?));
                }
                "--config-dir" => {
                    config_dir = Some(PathBuf::from(value_for("--config-dir")?));
                }
                "--data-dir" => {
                    data_dir = Some(PathBuf::from(value_for("--data-dir")?));
                }
                "--systemd-dir" => {
                    systemd_dir = Some(PathBuf::from(value_for("--systemd-dir")?));
                }
                "--bin-dir" => {
                    bin_dir = Some(PathBuf::from(value_for("--bin-dir")?));
                }
                "--nativelink-dir" => {
                    nativelink_dir = Some(PathBuf::from(value_for("--nativelink-dir")?));
                }
                "--credential-file" => {
                    credential_file = Some(PathBuf::from(value_for("--credential-file")?));
                }
                "--password-credential-file" => {
                    password_credential_file =
                        Some(PathBuf::from(value_for("--password-credential-file")?));
                }
                "--rotate-password" => match inline.as_deref() {
                    Some(value) => {
                        rotate_password = value.parse::<bool>().map_err(|_| {
                            format!(
                                "invalid value {value:?} for --rotate-password; expected true or false"
                            )
                        })?;
                    }
                    None => {
                        rotate_password = true;
                    }
                },
                "--systemd-creds" => {
                    systemd_creds = Some(value_for("--systemd-creds")?);
                }
                "--log-level" => {
                    log_level = Some(value_for("--log-level")?);
                }
                "--merge-tool" => {
                    merge_tool = Some(value_for("--merge-tool")?);
                }
                other => {
                    return Err(format!("unknown argument {other:?}; {USAGE}"));
                }
            }
        }

        let deployment_root = match deployment_root {
            Some(path) => path,
            None => default_root()?,
        };
        let plugin_dir = plugin_dir.unwrap_or_else(|| PathBuf::from(DEFAULT_PLUGIN_DIR));
        let config_dir = config_dir.unwrap_or_else(|| PathBuf::from(DEFAULT_CONFIG_DIR));
        let data_dir = data_dir.unwrap_or_else(|| PathBuf::from(DEFAULT_DATA_DIR));
        let systemd_dir = systemd_dir.unwrap_or_else(|| PathBuf::from(DEFAULT_SYSTEMD_DIR));
        let bin_dir = bin_dir.unwrap_or_else(|| PathBuf::from(DEFAULT_BIN_DIR));
        let nativelink_dir = nativelink_dir.unwrap_or_else(|| PathBuf::from(DEFAULT_NATIVELINK_DIR));
        let credential_file =
            credential_file.unwrap_or_else(|| PathBuf::from(DEFAULT_CREDENTIAL_FILE));
        let password_credential_file = password_credential_file
            .unwrap_or_else(|| PathBuf::from(DEFAULT_PASSWORD_CREDENTIAL_FILE));
        let systemd_creds = systemd_creds
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| DEFAULT_SYSTEMD_CREDS.to_string());

        let log_level_value = log_level
            .or_else(|| env("DEPLOY_LOG_LEVEL"))
            .unwrap_or_else(|| "info".to_string());
        let log_level = LogLevel::parse(&log_level_value).ok_or_else(|| {
            format!(
                "invalid log level {log_level_value:?}; expected trace, debug, info, warn, or error"
            )
        })?;

        let merge_tool = merge_tool
            .or_else(|| env("DEPLOY_MERGE_TOOL"))
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());

        Ok(Self {
            deployment_root,
            plugin_dir,
            config_dir,
            data_dir,
            systemd_dir,
            bin_dir,
            nativelink_dir,
            credential_file,
            password_credential_file,
            rotate_password,
            systemd_creds,
            log_level,
            merge_tool,
        })
    }
}

#[allow(dead_code)]
pub fn resolve_default_deployment_root() -> Result<PathBuf, String> {
    default_deployment_root()
}

#[allow(dead_code)]
pub fn ensure_parent(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("create {}: {error}", parent.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn parses_defaults_and_env_fallbacks() {
        let cli = Cli::from_args_with_env(
            args(&[]),
            |name| match name {
                "DEPLOY_LOG_LEVEL" => Some("debug".to_string()),
                "DEPLOY_MERGE_TOOL" => Some("  mytool {old} {merged} {new}  ".to_string()),
                _ => None,
            },
            || Ok(PathBuf::from("/tmp/deploy-root")),
        )
        .unwrap();
        assert_eq!(cli.deployment_root, PathBuf::from("/tmp/deploy-root"));
        assert_eq!(cli.plugin_dir, PathBuf::from(DEFAULT_PLUGIN_DIR));
        assert_eq!(cli.config_dir, PathBuf::from(DEFAULT_CONFIG_DIR));
        assert_eq!(cli.data_dir, PathBuf::from(DEFAULT_DATA_DIR));
        assert_eq!(cli.systemd_dir, PathBuf::from(DEFAULT_SYSTEMD_DIR));
        assert_eq!(cli.bin_dir, PathBuf::from(DEFAULT_BIN_DIR));
        assert_eq!(cli.nativelink_dir, PathBuf::from(DEFAULT_NATIVELINK_DIR));
        assert_eq!(cli.credential_file, PathBuf::from(DEFAULT_CREDENTIAL_FILE));
        assert_eq!(
            cli.password_credential_file,
            PathBuf::from(DEFAULT_PASSWORD_CREDENTIAL_FILE)
        );
        assert!(!cli.rotate_password);
        assert_eq!(cli.systemd_creds, DEFAULT_SYSTEMD_CREDS);
        assert_eq!(cli.log_level, LogLevel::Debug);
        assert_eq!(
            cli.merge_tool.as_deref(),
            Some("mytool {old} {merged} {new}")
        );
    }

    #[test]
    fn command_line_overrides_env() {
        let cli = Cli::from_args_with_env(
            args(&[
                "--deployment-root=/srv/deploy",
                "--plugin-dir",
                "/srv/plugins",
                "--config-dir=/srv/config",
                "--data-dir",
                "/srv/data",
                "--systemd-dir",
                "/srv/systemd",
                "--bin-dir=/srv/bin",
                "--nativelink-dir",
                "/srv/nativelink",
                "--credential-file=/srv/credentials/opencode.env.cred",
                "--password-credential-file",
                "/srv/credentials/opencode-password.cred",
                "--rotate-password",
                "--systemd-creds",
                "/opt/bin/systemd-creds",
                "--log-level",
                "warn",
                "--merge-tool=ed {old} {merged} {new}",
            ]),
            |_| Some("/should/not/win".to_string()),
            || Ok(PathBuf::from("/unused")),
        )
        .unwrap();
        assert_eq!(cli.deployment_root, PathBuf::from("/srv/deploy"));
        assert_eq!(cli.plugin_dir, PathBuf::from("/srv/plugins"));
        assert_eq!(cli.config_dir, PathBuf::from("/srv/config"));
        assert_eq!(cli.data_dir, PathBuf::from("/srv/data"));
        assert_eq!(cli.systemd_dir, PathBuf::from("/srv/systemd"));
        assert_eq!(cli.bin_dir, PathBuf::from("/srv/bin"));
        assert_eq!(cli.nativelink_dir, PathBuf::from("/srv/nativelink"));
        assert_eq!(
            cli.credential_file,
            PathBuf::from("/srv/credentials/opencode.env.cred")
        );
        assert_eq!(
            cli.password_credential_file,
            PathBuf::from("/srv/credentials/opencode-password.cred")
        );
        assert!(cli.rotate_password);
        assert_eq!(cli.systemd_creds, "/opt/bin/systemd-creds");
        assert_eq!(cli.log_level, LogLevel::Warn);
        assert_eq!(cli.merge_tool.as_deref(), Some("ed {old} {merged} {new}"));
    }

    #[test]
    fn rejects_bad_values() {
        assert!(Cli::from_args_with_env(
            args(&["--log-level", "loud"]),
            |_| None,
            || Ok(PathBuf::from("/tmp")),
        )
        .is_err());
        assert!(Cli::from_args_with_env(
            args(&["--unknown"]),
            |_| None,
            || Ok(PathBuf::from("/tmp")),
        )
        .is_err());
        assert!(Cli::from_args_with_env(
            args(&["--log-level"]),
            |_| None,
            || Ok(PathBuf::from("/tmp")),
        )
        .is_err());
        assert!(Cli::from_args_with_env(
            args(&["--password-credential-file"]),
            |_| None,
            || Ok(PathBuf::from("/tmp")),
        )
        .is_err());
        assert!(Cli::from_args_with_env(
            args(&["--rotate-password=maybe"]),
            |_| None,
            || Ok(PathBuf::from("/tmp")),
        )
        .is_err());
    }

    #[test]
    fn parses_rotate_password_inline_boolean() {
        let enabled = Cli::from_args_with_env(
            args(&["--rotate-password=true"]),
            |_| None,
            || Ok(PathBuf::from("/tmp")),
        )
        .unwrap();
        assert!(enabled.rotate_password);

        let disabled = Cli::from_args_with_env(
            args(&["--rotate-password=false"]),
            |_| None,
            || Ok(PathBuf::from("/tmp")),
        )
        .unwrap();
        assert!(!disabled.rotate_password);

        let overridden = Cli::from_args_with_env(
            args(&[
                "--password-credential-file=/tmp/override.cred",
                "--rotate-password=false",
            ]),
            |_| None,
            || Ok(PathBuf::from("/tmp")),
        )
        .unwrap();
        assert_eq!(
            overridden.password_credential_file,
            PathBuf::from("/tmp/override.cred")
        );
        assert!(!overridden.rotate_password);
    }
}
