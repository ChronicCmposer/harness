use crate::credentials::generate_password;
use deploy_api::{log_info, register_check, DeployContext, Logger};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

pub const TOKEN_FILE_NAME: &str = "dashboard-token";
pub const MIN_TOKEN_LEN: usize = 32;
pub const MAX_TOKEN_LEN: usize = 512;
const READ_LIMIT: u64 = 4096;

fn validate_contents(bytes: &[u8]) -> Result<String, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "it is not valid UTF-8".to_string())?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let token = text.trim();
    if token.is_empty() {
        return Err("it is empty".to_string());
    }
    if !token
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~'))
    {
        return Err("it may only contain letters, digits, '-', '.', '_' and '~'".to_string());
    }
    if token.len() < MIN_TOKEN_LEN {
        return Err(format!("it must be at least {MIN_TOKEN_LEN} characters long"));
    }
    if token.len() > MAX_TOKEN_LEN {
        return Err(format!("it must be at most {MAX_TOKEN_LEN} characters long"));
    }
    Ok(token.to_string())
}

fn validate_existing(path: &Path) -> Result<(), String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|error| {
            if error.raw_os_error() == Some(libc::ELOOP) {
                "it is a symlink".to_string()
            } else {
                format!("it could not be opened: {error}")
            }
        })?;
    let metadata = file
        .metadata()
        .map_err(|error| format!("it could not be inspected: {error}"))?;
    if !metadata.file_type().is_file() {
        return Err("it is not a regular file".to_string());
    }
    if metadata.uid() != unsafe { libc::geteuid() } {
        return Err("it is not owned by the current user".to_string());
    }
    if metadata.mode() & 0o777 != 0o600 {
        return Err("it must have owner-only permissions (0600)".to_string());
    }
    let mut bytes = Vec::new();
    file.take(READ_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "it could not be read".to_string())?;
    if bytes.len() as u64 > READ_LIMIT {
        return Err("it is larger than 4 KiB".to_string());
    }
    validate_contents(&bytes).map(|_| ())
}

fn create_dashboard_token(path: &Path, logger: &Logger) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            format!(
                "create dashboard data directory {}: {error}",
                parent.display()
            )
        })?;
    }
    let token = generate_password()?;
    let mut options = OpenOptions::new();
    options
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW);
    let mut file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            validate_existing(path)
                .map_err(|reason| format!("dashboard token {}: {reason}", path.display()))?;
            log_info!(logger, "dashboard token {}: reused", path.display());
            return Ok(());
        }
        Err(error) => {
            return Err(format!(
                "create dashboard token {}: {error}",
                path.display()
            ))
        }
    };
    if let Err(error) = file
        .write_all(token.as_bytes())
        .and_then(|()| file.sync_all())
    {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(format!("write dashboard token {}: {error}", path.display()));
    }
    drop(file);
    if let Err(error) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
        let _ = std::fs::remove_file(path);
        return Err(format!("chmod dashboard token {}: {error}", path.display()));
    }
    if unsafe { libc::geteuid() } == 0 {
        if let Err(error) = std::os::unix::fs::chown(path, Some(0), Some(0)) {
            let _ = std::fs::remove_file(path);
            return Err(format!("chown dashboard token {}: {error}", path.display()));
        }
    }
    log_info!(logger, "dashboard token {}: created", path.display());
    Ok(())
}

pub fn ensure_dashboard_token(data_dir: &Path, logger: &Logger) -> Result<(), String> {
    let path = data_dir.join(TOKEN_FILE_NAME);
    match std::fs::symlink_metadata(&path) {
        Ok(_) => {
            validate_existing(&path)
                .map_err(|reason| format!("dashboard token {}: {reason}", path.display()))?;
            log_info!(logger, "dashboard token {}: reused", path.display());
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            create_dashboard_token(&path, logger)
        }
        Err(error) => Err(format!(
            "inspect dashboard token {}: {error}",
            path.display()
        )),
    }
}

pub fn check_dashboard(context: &DeployContext, logger: &Logger) -> Result<(), String> {
    ensure_dashboard_token(context.data_dir(), logger)
}

register_check!("dashboard", check_dashboard);

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    const VALID_TOKEN: &str = "Abcdefghijklmnopqrstuvwxyz0123456789-._~";

    fn temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "harness-dashboard-token-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn write_token(path: &Path, contents: &[u8], mode: u32) {
        std::fs::write(path, contents).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn creates_token_when_missing_and_reuses_it() {
        let dir = temp_dir("create");
        let data_dir = dir.join("data");
        let logger = Logger::new();
        ensure_dashboard_token(&data_dir, &logger).unwrap();
        let path = data_dir.join(TOKEN_FILE_NAME);
        let metadata = std::fs::symlink_metadata(&path).unwrap();
        assert!(metadata.file_type().is_file());
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        if unsafe { libc::geteuid() } == 0 {
            assert_eq!(metadata.uid(), 0);
            assert_eq!(metadata.gid(), 0);
        }
        let first = std::fs::read_to_string(&path).unwrap();
        let token = first.trim();
        assert!(token.len() >= MIN_TOKEN_LEN && token.len() <= MAX_TOKEN_LEN);
        assert!(token.bytes().all(|byte| byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'.' | b'_' | b'~')));
        ensure_dashboard_token(&data_dir, &logger).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preserves_existing_valid_token() {
        let dir = temp_dir("preserve");
        let data_dir = dir.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let path = data_dir.join(TOKEN_FILE_NAME);
        write_token(&path, format!("{VALID_TOKEN}\n").as_bytes(), 0o600);
        ensure_dashboard_token(&data_dir, &Logger::new()).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            format!("{VALID_TOKEN}\n")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_invalid_existing_token_without_replacing_it() {
        let dir = temp_dir("invalid");
        let data_dir = dir.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let path = data_dir.join(TOKEN_FILE_NAME);

        write_token(&path, VALID_TOKEN.as_bytes(), 0o644);
        let error = ensure_dashboard_token(&data_dir, &Logger::new()).unwrap_err();
        assert!(error.contains("owner-only permissions (0600)"), "{error}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            VALID_TOKEN
        );

        write_token(&path, b"short", 0o600);
        let error = ensure_dashboard_token(&data_dir, &Logger::new()).unwrap_err();
        assert!(error.contains("at least 32 characters long"), "{error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "short");

        let bad_chars = format!("{}!", "s".repeat(MIN_TOKEN_LEN));
        write_token(&path, bad_chars.as_bytes(), 0o600);
        let error = ensure_dashboard_token(&data_dir, &Logger::new()).unwrap_err();
        assert!(error.contains("'-', '.', '_' and '~'"), "{error}");
        assert!(!error.contains(&bad_chars), "{error}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            bad_chars
        );

        let too_long = "a".repeat(MAX_TOKEN_LEN + 1);
        write_token(&path, too_long.as_bytes(), 0o600);
        let error = ensure_dashboard_token(&data_dir, &Logger::new()).unwrap_err();
        assert!(error.contains("at most 512 characters long"), "{error}");
        assert!(!error.contains(&too_long), "{error}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            too_long
        );

        std::fs::remove_file(&path).unwrap();
        let target = data_dir.join("real-token");
        write_token(&target, VALID_TOKEN.as_bytes(), 0o600);
        std::os::unix::fs::symlink(&target, &path).unwrap();
        let error = ensure_dashboard_token(&data_dir, &Logger::new()).unwrap_err();
        assert!(error.contains("it is a symlink"), "{error}");
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            VALID_TOKEN
        );

        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let error = ensure_dashboard_token(&data_dir, &Logger::new()).unwrap_err();
        assert!(error.contains("it is not a regular file"), "{error}");
        assert!(path.is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_dashboard_provisions_token_from_context_data_dir() {
        let dir = temp_dir("check");
        let data_dir = dir.join("host-data");
        let context = DeployContext::new(
            dir.join("deployment"),
            dir.join("plugins"),
            dir.join("config"),
            data_dir.clone(),
        );
        check_dashboard(&context, &Logger::new()).unwrap();
        let path = data_dir.join(TOKEN_FILE_NAME);
        let metadata = std::fs::symlink_metadata(&path).unwrap();
        assert!(metadata.file_type().is_file());
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        let ids: Vec<&str> = deploy_api::registered_checks()
            .iter()
            .map(|check| check.id)
            .collect();
        assert!(ids.contains(&"dashboard"), "{ids:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
