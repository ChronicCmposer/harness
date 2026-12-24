use deploy_api::{log_info, Logger};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const CREDENTIAL_NAME: &str = "opencode-env";
pub const CREDENTIAL_KEYS: &[&str] = &["BRAVE_API_KEY", "OPENCODE_API_KEY", "OPENCODE_CORS"];
pub const PASSWORD_CREDENTIAL_NAME: &str = "opencode-password";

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
            "no credential values found: set BRAVE_API_KEY (and optionally OPENCODE_API_KEY or OPENCODE_CORS) in the deploy environment"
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

fn fill_random_bytes<F>(buffer: &mut [u8], mut source: F) -> Result<(), String>
where
    F: FnMut(&mut [u8]) -> Result<usize, std::io::Error>,
{
    let mut filled = 0;
    while filled < buffer.len() {
        let remaining_len = buffer.len() - filled;
        match source(&mut buffer[filled..]) {
            Ok(0) => return Err("random source returned zero bytes".to_string()),
            Ok(count) if count <= remaining_len => filled += count,
            Ok(count) => {
                return Err(format!(
                    "random source returned {count} bytes for a {remaining_len}-byte buffer"
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(format!("random source failed: {error}")),
        }
    }
    Ok(())
}

fn getrandom_bytes(buffer: &mut [u8]) -> Result<usize, std::io::Error> {
    let result = unsafe { libc::getrandom(buffer.as_mut_ptr().cast(), buffer.len(), 0) };
    if result < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(result as usize)
    }
}

pub fn generate_password() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    fill_random_bytes(&mut bytes, getrandom_bytes)
        .map_err(|error| format!("generate password with getrandom: {error}"))?;
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut password = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        password.push(HEX[(byte >> 4) as usize] as char);
        password.push(HEX[(byte & 0x0f) as usize] as char);
    }
    Ok(password)
}

fn unique_password_output_path(parent: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(
        ".{PASSWORD_CREDENTIAL_NAME}.cred.tmp-{}-{nanos}-{counter}",
        std::process::id()
    ))
}

fn redact_secret(text: &str, secret: &str) -> String {
    if secret.is_empty() {
        text.to_string()
    } else {
        text.replace(secret, "[REDACTED]")
    }
}

pub fn ensure_password_credential(
    credential_file: &Path,
    systemd_creds: &str,
    rotate: bool,
    logger: &Logger,
) -> Result<(), String> {
    let existed = match std::fs::symlink_metadata(credential_file) {
        Ok(_) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => {
            return Err(format!(
                "inspect password credential {}: {error}",
                credential_file.display()
            ));
        }
    };
    if existed && !rotate {
        log_info!(
            logger,
            "password credential {} (name={PASSWORD_CREDENTIAL_NAME}): reused",
            credential_file.display()
        );
        return Ok(());
    }

    let parent = credential_file.parent().ok_or_else(|| {
        format!(
            "password credential file {} has no parent directory",
            credential_file.display()
        )
    })?;
    create_private_directory(parent)?;

    let password = generate_password()?;
    let temp = PrivateTemp::new()?;
    let input = temp.path().join("opencode.password");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&input)
        .map_err(|error| {
            format!(
                "create plaintext password temp {}: {error}",
                input.display()
            )
        })?;
    file.write_all(password.as_bytes())
        .and_then(|()| file.write_all(b"\n"))
        .and_then(|()| file.sync_all())
        .map_err(|error| format!("write plaintext password temp: {error}"))?;
    drop(file);

    let output_temp = unique_password_output_path(parent);
    let output = std::process::Command::new(systemd_creds)
        .arg("encrypt")
        .arg("--with-key=host")
        .arg(format!("--name={PASSWORD_CREDENTIAL_NAME}"))
        .arg(&input)
        .arg(&output_temp)
        .output();
    let _ = std::fs::remove_file(&input);

    let output = match output {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let _ = std::fs::remove_file(&output_temp);
            return Err(format!(
                "systemd-creds executable {systemd_creds:?} is unavailable: {error}; install systemd or pass --systemd-creds <PATH>"
            ));
        }
        Err(error) => {
            let _ = std::fs::remove_file(&output_temp);
            return Err(format!("run systemd-creds {systemd_creds:?}: {error}"));
        }
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = redact_secret(stderr.trim(), &password);
        let _ = std::fs::remove_file(&output_temp);
        return Err(format!(
            "systemd-creds encrypt failed with status {}: {stderr}; ensure host credential keys are available with systemd-creds setup or --with-key=host support",
            output.status
        ));
    }

    if let Err(error) =
        std::fs::set_permissions(&output_temp, std::fs::Permissions::from_mode(0o600))
    {
        let _ = std::fs::remove_file(&output_temp);
        return Err(format!(
            "chmod password credential {}: {error}",
            credential_file.display()
        ));
    }
    if current_uid() == Some(0) {
        if let Err(error) = std::os::unix::fs::chown(&output_temp, Some(0), Some(0)) {
            let _ = std::fs::remove_file(&output_temp);
            return Err(format!(
                "chown password credential {}: {error}",
                credential_file.display()
            ));
        }
    }
    if let Err(error) = std::fs::rename(&output_temp, credential_file) {
        let _ = std::fs::remove_file(&output_temp);
        return Err(format!(
            "replace password credential {}: {error}",
            credential_file.display()
        ));
    }

    let action = if existed { "rotated" } else { "created" };
    log_info!(
        logger,
        "password credential {} (name={PASSWORD_CREDENTIAL_NAME}): {action}",
        credential_file.display()
    );
    Ok(())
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

        let with_cors = collect_secret_entries(|name| match name {
            "BRAVE_API_KEY" => Some("brave-secret".to_string()),
            "OPENCODE_CORS" => Some("https://code.cmposer.cc".to_string()),
            _ => None,
        })
        .unwrap();
        assert_eq!(
            with_cors,
            vec![
                ("BRAVE_API_KEY".to_string(), "brave-secret".to_string()),
                (
                    "OPENCODE_CORS".to_string(),
                    "https://code.cmposer.cc".to_string()
                )
            ]
        );

        assert!(collect_secret_entries(|_| None).is_err());
        assert!(collect_secret_entries(|name| match name {
            "BRAVE_API_KEY" => Some("line1\nline2".to_string()),
            _ => None,
        })
        .is_err());
        assert!(collect_secret_entries(|name| match name {
            "OPENCODE_CORS" => Some("https://code.cmposer.cc\n".to_string()),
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
                "OPENCODE_CORS" => Some("https://code.cmposer.cc".to_string()),
                _ => None,
            },
            &logger,
        )
        .unwrap();
        assert_eq!(
            keys,
            vec!["BRAVE_API_KEY", "OPENCODE_API_KEY", "OPENCODE_CORS"]
        );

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
        assert_eq!(
            copied,
            "BRAVE_API_KEY=brave-secret\nOPENCODE_API_KEY=opencode-secret\nOPENCODE_CORS=https://code.cmposer.cc\n"
        );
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

    fn recorded_password(path: &Path) -> String {
        let content = std::fs::read_to_string(path).unwrap();
        assert!(content.ends_with('\n'), "{content:?}");
        assert_eq!(content.matches('\n').count(), 1, "{content:?}");
        let password = content.trim_end_matches('\n').to_string();
        assert_eq!(password.len(), 64);
        assert!(
            password
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
            "{password}"
        );
        password
    }

    fn recorded_args(path: &Path) -> Vec<String> {
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|line| line.to_string())
            .collect()
    }

    #[test]
    fn fills_random_buffer_across_interrupts_and_partial_reads() {
        let mut buffer = [0u8; 8];
        let mut calls = 0;
        fill_random_bytes(&mut buffer, |chunk| {
            calls += 1;
            match calls {
                1 => Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "interrupted",
                )),
                2 => {
                    chunk[..3].copy_from_slice(&[1, 2, 3]);
                    Ok(3)
                }
                3 => {
                    for (offset, byte) in chunk.iter_mut().enumerate() {
                        *byte = (4 + offset) as u8;
                    }
                    Ok(chunk.len())
                }
                _ => panic!("unexpected extra random source call"),
            }
        })
        .unwrap();
        assert_eq!(buffer, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(calls, 3);

        let mut small = [0u8; 2];
        let error = fill_random_bytes(&mut small, |_| Ok(0)).unwrap_err();
        assert!(error.contains("zero bytes"), "{error}");
        let error = fill_random_bytes(&mut small, |_| Ok(3)).unwrap_err();
        assert!(error.contains("3 bytes"), "{error}");
        let error = fill_random_bytes(&mut small, |_| {
            Err(std::io::Error::new(std::io::ErrorKind::Other, "boom"))
        })
        .unwrap_err();
        assert!(error.contains("random source failed"), "{error}");
    }

    #[test]
    fn generates_distinct_lowercase_hex_passwords() {
        let first = generate_password().unwrap();
        let second = generate_password().unwrap();
        for password in [&first, &second] {
            assert_eq!(password.len(), 64);
            assert!(
                password
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
                "{password}"
            );
        }
        assert_ne!(first, second);
    }

    #[test]
    fn creates_password_credential_when_missing_and_cleans_plaintext() {
        let dir = temp_dir("create-password");
        let args_file = dir.join("args");
        let copy_file = dir.join("input-copy");
        let input_mode_file = dir.join("input-mode");
        let input_dir_mode_file = dir.join("input-dir-mode");
        let shim = write_shim(
            &dir,
            &format!(
                "#!/bin/sh\nset -eu\nprintf '%s\\n' \"$@\" > '{}'\ncp \"$4\" '{}'\nstat -c '%a' \"$4\" > '{}'\nstat -c '%a' \"$(dirname \"$4\")\" > '{}'\nprintf 'CIPHERTEXT\\n' > \"$5\"\n",
                args_file.display(),
                copy_file.display(),
                input_mode_file.display(),
                input_dir_mode_file.display()
            ),
        );
        let credential_file = dir.join("credentials/opencode-password.cred");
        let logger = Logger::new();
        ensure_password_credential(
            &credential_file,
            shim.to_str().unwrap(),
            false,
            &logger,
        )
        .unwrap();

        let args = recorded_args(&args_file);
        assert_eq!(args.len(), 5);
        assert_eq!(args[0], "encrypt");
        assert_eq!(args[1], "--with-key=host");
        assert_eq!(args[2], "--name=opencode-password");
        let input = PathBuf::from(&args[3]);
        let output = PathBuf::from(&args[4]);
        assert_eq!(output.parent(), credential_file.parent());
        assert!(!output.exists(), "temp ciphertext {} remained", output.display());
        assert!(!input.exists(), "plaintext temp {} remained", input.display());
        assert!(
            !input.parent().unwrap().exists(),
            "plaintext temp directory remained"
        );
        assert_eq!(
            std::fs::read_to_string(&input_mode_file).unwrap().trim(),
            "600"
        );
        assert_eq!(
            std::fs::read_to_string(&input_dir_mode_file)
                .unwrap()
                .trim(),
            "700"
        );

        let password = recorded_password(&copy_file);
        assert_eq!(
            std::fs::read_to_string(&copy_file).unwrap(),
            format!("{password}\n")
        );
        assert_eq!(
            std::fs::read_to_string(&credential_file).unwrap(),
            "CIPHERTEXT\n"
        );
        assert!(!std::fs::read_to_string(&credential_file)
            .unwrap()
            .contains(&password));
        assert_eq!(
            std::fs::metadata(&credential_file)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        let credential_dir = credential_file.parent().unwrap();
        assert_eq!(
            std::fs::metadata(credential_dir)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        if current_uid() == Some(0) {
            let file_meta = std::fs::metadata(&credential_file).unwrap();
            assert_eq!(file_meta.uid(), 0);
            assert_eq!(file_meta.gid(), 0);
            let dir_meta = std::fs::metadata(credential_dir).unwrap();
            assert_eq!(dir_meta.uid(), 0);
            assert_eq!(dir_meta.gid(), 0);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preserves_existing_password_credential_without_invoking_systemd_creds() {
        let dir = temp_dir("preserve-password");
        let marker = dir.join("invoked");
        let shim = write_shim(
            &dir,
            &format!("#!/bin/sh\ntouch '{}'\nexit 99\n", marker.display()),
        );
        let credential_file = dir.join("credentials/opencode-password.cred");
        std::fs::create_dir_all(credential_file.parent().unwrap()).unwrap();
        std::fs::write(&credential_file, b"EXISTING-CIPHERTEXT\n").unwrap();
        let logger = Logger::new();
        ensure_password_credential(
            &credential_file,
            shim.to_str().unwrap(),
            false,
            &logger,
        )
        .unwrap();
        assert_eq!(
            std::fs::read(&credential_file).unwrap(),
            b"EXISTING-CIPHERTEXT\n"
        );
        assert!(!marker.exists(), "systemd-creds shim was invoked");
        let entries: Vec<_> = std::fs::read_dir(credential_file.parent().unwrap())
            .unwrap()
            .collect();
        assert_eq!(entries.len(), 1, "credential dir gained extra files");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn creates_then_rotates_password_credential_with_new_password() {
        let dir = temp_dir("rotate-password");
        let count_file = dir.join("count");
        let args_prefix = dir.join("args-");
        let copy_prefix = dir.join("input-copy-");
        let shim = write_shim(
            &dir,
            &format!(
                "#!/bin/sh\nset -eu\ncount=$(cat '{count}' 2>/dev/null || echo 0)\ncount=$((count + 1))\nprintf '%s' \"$count\" > '{count}'\nprintf '%s\\n' \"$@\" > \"{args}$count\"\ncp \"$4\" \"{copy}$count\"\nprintf 'CIPHERTEXT-%s\\n' \"$count\" > \"$5\"\n",
                count = count_file.display(),
                args = args_prefix.display(),
                copy = copy_prefix.display()
            ),
        );
        let credential_file = dir.join("credentials/opencode-password.cred");
        let logger = Logger::new();
        ensure_password_credential(
            &credential_file,
            shim.to_str().unwrap(),
            false,
            &logger,
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&credential_file).unwrap(),
            "CIPHERTEXT-1\n"
        );
        let first_password = recorded_password(&PathBuf::from(format!(
            "{}1",
            copy_prefix.display()
        )));

        ensure_password_credential(
            &credential_file,
            shim.to_str().unwrap(),
            true,
            &logger,
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&credential_file).unwrap(),
            "CIPHERTEXT-2\n"
        );
        let second_password = recorded_password(&PathBuf::from(format!(
            "{}2",
            copy_prefix.display()
        )));
        assert_ne!(first_password, second_password);
        assert!(!std::fs::read_to_string(&credential_file)
            .unwrap()
            .contains(&first_password));
        assert!(!std::fs::read_to_string(&credential_file)
            .unwrap()
            .contains(&second_password));
        assert_eq!(
            std::fs::metadata(&credential_file)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        for index in 1..=2 {
            let args = recorded_args(&PathBuf::from(format!(
                "{}{index}",
                args_prefix.display()
            )));
            assert_eq!(args.len(), 5);
            assert_eq!(args[0], "encrypt");
            assert_eq!(args[1], "--with-key=host");
            assert_eq!(args[2], "--name=opencode-password");
            let output = PathBuf::from(&args[4]);
            assert_eq!(output.parent(), credential_file.parent());
            assert!(!output.exists(), "temp ciphertext {} remained", output.display());
        }
        let entries: Vec<_> = std::fs::read_dir(credential_file.parent().unwrap())
            .unwrap()
            .collect();
        assert_eq!(entries.len(), 1, "credential dir retained temp files");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_password_encryption_cleans_temp_and_redacts_secret() {
        let dir = temp_dir("password-encrypt-fail");
        let copy_file = dir.join("input-copy");
        let input_path_file = dir.join("input-path");
        let shim = write_shim(
            &dir,
            &format!(
                "#!/bin/sh\nprintf '%s' \"$4\" > '{}'\ncp \"$4\" '{}'\ncat \"$4\" >&2\nexit 1\n",
                input_path_file.display(),
                copy_file.display()
            ),
        );
        let credential_file = dir.join("credentials/opencode-password.cred");
        let logger = Logger::new();
        let error = ensure_password_credential(
            &credential_file,
            shim.to_str().unwrap(),
            false,
            &logger,
        )
        .unwrap_err();
        let password = recorded_password(&copy_file);
        assert!(error.contains("systemd-creds encrypt failed"), "{error}");
        assert!(error.contains("systemd-creds setup"), "{error}");
        assert!(error.contains("[REDACTED]"), "{error}");
        assert!(!error.contains(&password), "{error}");
        assert!(!credential_file.exists());
        let input = PathBuf::from(std::fs::read_to_string(&input_path_file).unwrap());
        assert!(!input.exists(), "plaintext temp {} remained", input.display());
        assert!(
            !input.parent().unwrap().exists(),
            "plaintext temp directory remained"
        );
        let entries: Vec<_> = std::fs::read_dir(credential_file.parent().unwrap())
            .unwrap()
            .collect();
        assert!(entries.is_empty(), "credential dir retained temp files");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_password_rotation_preserves_existing_credential() {
        let dir = temp_dir("password-rotate-fail");
        let input_path_file = dir.join("input-path");
        let shim = write_shim(
            &dir,
            &format!(
                "#!/bin/sh\nprintf '%s' \"$4\" > '{}'\necho 'rotation failure' >&2\nexit 1\n",
                input_path_file.display()
            ),
        );
        let credential_file = dir.join("credentials/opencode-password.cred");
        std::fs::create_dir_all(credential_file.parent().unwrap()).unwrap();
        std::fs::write(&credential_file, b"ORIGINAL-CIPHERTEXT\n").unwrap();
        let logger = Logger::new();
        let error = ensure_password_credential(
            &credential_file,
            shim.to_str().unwrap(),
            true,
            &logger,
        )
        .unwrap_err();
        assert!(error.contains("systemd-creds encrypt failed"), "{error}");
        assert_eq!(
            std::fs::read(&credential_file).unwrap(),
            b"ORIGINAL-CIPHERTEXT\n"
        );
        let input = PathBuf::from(std::fs::read_to_string(&input_path_file).unwrap());
        assert!(!input.exists(), "plaintext temp {} remained", input.display());
        assert!(
            !input.parent().unwrap().exists(),
            "plaintext temp directory remained"
        );
        let entries: Vec<_> = std::fs::read_dir(credential_file.parent().unwrap())
            .unwrap()
            .collect();
        assert_eq!(entries.len(), 1, "credential dir retained temp files");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_missing_systemd_creds_for_password_with_remediation() {
        let dir = temp_dir("missing-password-creds");
        let credential_file = dir.join("credentials/opencode-password.cred");
        let missing = dir.join("does-not-exist/systemd-creds");
        let logger = Logger::new();
        let error = ensure_password_credential(
            &credential_file,
            missing.to_str().unwrap(),
            false,
            &logger,
        )
        .unwrap_err();
        assert!(error.contains("unavailable"), "{error}");
        assert!(error.contains("--systemd-creds"), "{error}");
        assert!(!credential_file.exists());
        let credential_dir = credential_file.parent().unwrap();
        assert_eq!(
            std::fs::metadata(credential_dir)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        let entries: Vec<_> = std::fs::read_dir(credential_dir).unwrap().collect();
        assert!(entries.is_empty(), "credential dir retained temp files");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
