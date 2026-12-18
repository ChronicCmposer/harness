use deploy_api::{log_info, Logger};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const CREDENTIAL_NAME: &str = "opencode-env";
pub const CREDENTIAL_KEYS: &[&str] = &["BRAVE_API_KEY", "OPENCODE_API_KEY"];

struct PrivateTemp {
    path: PathBuf,
}

impl PrivateTemp {
    fn new() -> Result<Self, String> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "harness-deploy-cred-{}-{nanos}-{counter}",
            std::process::id()
        ));
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        builder
            .create(&path)
            .map_err(|error| format!("create private temp dir {}: {error}", path.display()))?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PrivateTemp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub fn collect_secret_entries<F>(env: F) -> Result<Vec<(String, String)>, String>
where
    F: Fn(&str) -> Option<String>,
{
    let mut entries = Vec::new();
    for key in CREDENTIAL_KEYS {
        let Some(value) = env(key) else { continue };
        if value.is_empty() {
            continue;
        }
        if value.contains('\n') || value.contains('\r') {
            return Err(format!(
                "{key} contains a newline; credential env files require one KEY=value per line"
            ));
        }
        entries.push(((*key).to_string(), value));
    }
    if entries.is_empty() {
        return Err(
            "no credential values found: set BRAVE_API_KEY (and optionally OPENCODE_API_KEY) in the deploy environment"
                .to_string(),
        );
    }
    Ok(entries)
}

fn current_uid() -> Option<u32> {
    std::fs::metadata("/proc/self").ok().map(|meta| meta.uid())
}

fn create_private_directory(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path)
        .map_err(|error| format!("create credential directory {}: {error}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
        .map_err(|error| format!("chmod credential directory {}: {error}", path.display()))?;
    if current_uid() == Some(0) {
        std::os::unix::fs::chown(path, Some(0), Some(0))
            .map_err(|error| format!("chown credential directory {}: {error}", path.display()))?;
    }
    Ok(())
}

pub fn create_encrypted_credential<F>(
    credential_file: &Path,
    systemd_creds: &str,
    env: F,
    logger: &Logger,
) -> Result<Vec<String>, String>
where
    F: Fn(&str) -> Option<String>,
{
    let entries = collect_secret_entries(env)?;
    let parent = credential_file.parent().ok_or_else(|| {
        format!(
            "credential file {} has no parent directory",
            credential_file.display()
        )
    })?;
    create_private_directory(parent)?;

    let temp = PrivateTemp::new()?;
    let input = temp.path().join("opencode.env");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&input)
        .map_err(|error| format!("create plaintext credential temp {}: {error}", input.display()))?;
    for (key, value) in &entries {
        writeln!(file, "{key}={value}")
            .map_err(|error| format!("write plaintext credential temp: {error}"))?;
    }
    file.sync_all()
        .map_err(|error| format!("sync plaintext credential temp: {error}"))?;
    drop(file);

    let output = std::process::Command::new(systemd_creds)
        .arg("encrypt")
        .arg("--with-key=host")
        .arg(format!("--name={CREDENTIAL_NAME}"))
        .arg(&input)
        .arg(credential_file)
        .output();
    let _ = std::fs::remove_file(&input);

    let output = match output {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!(
                "systemd-creds executable {systemd_creds:?} is unavailable: {error}; install systemd or pass --systemd-creds <PATH>"
            ));
        }
        Err(error) => {
            return Err(format!(
                "run systemd-creds {systemd_creds:?}: {error}"
            ));
        }
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = stderr.trim();
        return Err(format!(
            "systemd-creds encrypt failed with status {}: {stderr}; ensure host credential keys are available with systemd-creds setup or --with-key=host support",
            output.status
        ));
    }

    std::fs::set_permissions(credential_file, std::fs::Permissions::from_mode(0o600))
        .map_err(|error| {
            format!(
                "chmod credential file {}: {error}",
                credential_file.display()
            )
        })?;
    if current_uid() == Some(0) {
        std::os::unix::fs::chown(credential_file, Some(0), Some(0)).map_err(|error| {
            format!(
                "chown credential file {}: {error}",
                credential_file.display()
            )
        })?;
    }

    let keys: Vec<String> = entries.iter().map(|(key, _)| key.clone()).collect();
    log_info!(
        logger,
        "encrypted deploy credential {} (keys: {})",
        credential_file.display(),
        keys.join(", ")
    );
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Read;

    fn temp_dir(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "harness-credentials-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn write_shim(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("systemd-creds-shim");
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn collects_present_secret_entries_only() {
        let both = collect_secret_entries(|name| match name {
            "BRAVE_API_KEY" => Some("brave-secret".to_string()),
            "OPENCODE_API_KEY" => Some("opencode-secret".to_string()),
            _ => None,
        })
        .unwrap();
        assert_eq!(
            both,
            vec![
                ("BRAVE_API_KEY".to_string(), "brave-secret".to_string()),
                ("OPENCODE_API_KEY".to_string(), "opencode-secret".to_string())
            ]
        );

        let brave_only = collect_secret_entries(|name| match name {
            "BRAVE_API_KEY" => Some("brave-secret".to_string()),
            "OPENCODE_API_KEY" => Some(String::new()),
            _ => None,
        })
        .unwrap();
        assert_eq!(
            brave_only,
            vec![("BRAVE_API_KEY".to_string(), "brave-secret".to_string())]
        );

        assert!(collect_secret_entries(|_| None).is_err());
        assert!(collect_secret_entries(|name| match name {
            "BRAVE_API_KEY" => Some("line1\nline2".to_string()),
            _ => None,
        })
        .is_err());
    }

    #[test]
    fn encrypts_with_shim_and_cleans_plaintext() {
        let dir = temp_dir("encrypt");
        let args_file = dir.join("args");
        let copy_file = dir.join("input-copy");
        let shim = write_shim(
            &dir,
            &format!(
                "#!/bin/sh\nset -eu\nprintf '%s\\n' \"$@\" > '{}'\ncp \"$4\" '{}'\nprintf 'CIPHERTEXT\\n' > \"$5\"\n",
                args_file.display(),
                copy_file.display()
            ),
        );
        let credential_file = dir.join("credentials/opencode.env.cred");
        let logger = Logger::new();
        let keys = create_encrypted_credential(
            &credential_file,
            shim.to_str().unwrap(),
            |name| match name {
                "BRAVE_API_KEY" => Some("brave-secret".to_string()),
                "OPENCODE_API_KEY" => Some("opencode-secret".to_string()),
                _ => None,
            },
            &logger,
        )
        .unwrap();
        assert_eq!(keys, vec!["BRAVE_API_KEY", "OPENCODE_API_KEY"]);

        let args: Vec<String> = std::fs::read_to_string(&args_file)
            .unwrap()
            .lines()
            .map(|line| line.to_string())
            .collect();
        assert_eq!(args.len(), 5);
        assert_eq!(args[0], "encrypt");
        assert_eq!(args[1], "--with-key=host");
        assert_eq!(args[2], "--name=opencode-env");
        assert_eq!(args[4], credential_file.to_string_lossy());
        let input = PathBuf::from(&args[3]);
        assert!(!input.exists(), "plaintext temp {} remained", input.display());

        let mut copied = String::new();
        File::open(&copy_file)
            .unwrap()
            .read_to_string(&mut copied)
            .unwrap();
        assert_eq!(copied, "BRAVE_API_KEY=brave-secret\nOPENCODE_API_KEY=opencode-secret\n");
        assert_eq!(
            std::fs::read_to_string(&credential_file).unwrap(),
            "CIPHERTEXT\n"
        );
        assert!(!std::fs::read_to_string(&credential_file)
            .unwrap()
            .contains("brave-secret"));
        assert_eq!(
            std::fs::metadata(&credential_file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(credential_file.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_encryption_failure_without_leaking_secrets() {
        let dir = temp_dir("fail");
        let input_record = dir.join("input-path");
        let shim = write_shim(
            &dir,
            &format!(
                "#!/bin/sh\nprintf '%s' \"$4\" > '{}'\necho 'simulated encryption failure' >&2\nexit 1\n",
                input_record.display()
            ),
        );
        let credential_file = dir.join("credentials/opencode.env.cred");
        let logger = Logger::new();
        let error = create_encrypted_credential(
            &credential_file,
            shim.to_str().unwrap(),
            |name| match name {
                "BRAVE_API_KEY" => Some("super-brave-secret".to_string()),
                "OPENCODE_API_KEY" => Some("super-opencode-secret".to_string()),
                _ => None,
            },
            &logger,
        )
        .unwrap_err();
        assert!(error.contains("systemd-creds encrypt failed"), "{error}");
        assert!(error.contains("systemd-creds setup"), "{error}");
        assert!(!error.contains("super-brave-secret"));
        assert!(!error.contains("super-opencode-secret"));
        let input = PathBuf::from(std::fs::read_to_string(&input_record).unwrap());
        assert!(!input.exists());
        assert!(!credential_file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_missing_systemd_creds_with_remediation() {
        let dir = temp_dir("missing");
        let credential_file = dir.join("credentials/opencode.env.cred");
        let missing = dir.join("does-not-exist/systemd-creds");
        let logger = Logger::new();
        let error = create_encrypted_credential(
            &credential_file,
            missing.to_str().unwrap(),
            |name| match name {
                "BRAVE_API_KEY" => Some("top-secret-value".to_string()),
                _ => None,
            },
            &logger,
        )
        .unwrap_err();
        assert!(error.contains("unavailable"), "{error}");
        assert!(error.contains("--systemd-creds"), "{error}");
        assert!(!error.contains("top-secret-value"));
        assert!(!credential_file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
