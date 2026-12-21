use crate::process::{describe_streams, run_bounded, status_suffix};
use deploy_api::{log_info, register_check, DeployContext, Logger};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const OPENCODE_ARCHIVE: &str = "opencode-container.tar";
pub const PLAYWRIGHT_ARCHIVE: &str = "playwright-container.tar";
pub const IMPORT_ARCHIVES: [&str; 2] = [OPENCODE_ARCHIVE, PLAYWRIGHT_ARCHIVE];
pub const DEFAULT_IMPORT_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Clone, Debug)]
pub struct ImageImporter {
    pub ctr: PathBuf,
    pub timeout: Duration,
}

impl ImageImporter {
    pub fn new(ctr: impl Into<PathBuf>) -> Self {
        Self {
            ctr: ctr.into(),
            timeout: DEFAULT_IMPORT_TIMEOUT,
        }
    }

    pub fn run(&self, deployment_root: &Path) -> Result<(), String> {
        let archives = resolve_archives(deployment_root)?;
        for archive_path in archives {
            self.import_archive(&archive_path)?;
        }
        Ok(())
    }

    fn import_archive(&self, archive_path: &Path) -> Result<(), String> {
        let args = vec![
            "images".to_string(),
            "import".to_string(),
            archive_path.display().to_string(),
        ];
        let command = format!("{} {}", self.ctr.display(), args.join(" "));
        let output = run_bounded(&self.ctr, &args, self.timeout).map_err(|error| {
            format!(
                "container image import failed for {}: `{command}`: {error}",
                archive_path.display()
            )
        })?;
        if !output.success() {
            return Err(format!(
                "container image import failed for {}: `{command}` failed{}: {}",
                archive_path.display(),
                status_suffix(output.code),
                describe_streams(&output)
            ));
        }
        log_info!(
            Logger::new(),
            "imported container image archive {}",
            archive_path.display()
        );
        Ok(())
    }
}

fn resolve_archives(deployment_root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::with_capacity(IMPORT_ARCHIVES.len());
    for archive in IMPORT_ARCHIVES {
        let path = deployment_root.join(archive);
        let metadata = std::fs::symlink_metadata(&path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                format!("missing container image archive: {}", path.display())
            } else {
                format!("stat container image archive {}: {error}", path.display())
            }
        })?;
        if !metadata.file_type().is_file() {
            return Err(format!(
                "container image archive {} is not a regular file",
                path.display()
            ));
        }
        paths.push(path);
    }
    Ok(paths)
}

pub fn check_images(context: &DeployContext, _logger: &Logger) -> Result<(), String> {
    ImageImporter::new("ctr").run(context.deployment_root())
}

register_check!("images", check_images);

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Instant;

    fn temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "harness-image-import-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn write_shim(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("ctr-shim");
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn write_archives(root: &Path) {
        std::fs::write(root.join(OPENCODE_ARCHIVE), b"opencode").unwrap();
        std::fs::write(root.join(PLAYWRIGHT_ARCHIVE), b"playwright").unwrap();
    }

    fn importer(shim: &Path) -> ImageImporter {
        let mut importer = ImageImporter::new(shim);
        importer.timeout = Duration::from_secs(5);
        importer
    }

    #[test]
    fn imports_both_archives_in_order_with_absolute_paths() {
        let dir = temp_dir("success");
        let root = dir.join("deployment");
        std::fs::create_dir_all(&root).unwrap();
        write_archives(&root);
        let log = dir.join("invocations");
        let shim = write_shim(
            &dir,
            &format!(
                "#!/bin/sh\n\
                 printf '%s\\n' \"$*\" >> '{}'\n\
                 exit 0\n",
                log.display()
            ),
        );

        importer(&shim).run(&root).unwrap();

        let recorded = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<String> = recorded.lines().map(str::to_string).collect();
        assert_eq!(
            lines,
            vec![
                format!(
                    "images import {}",
                    root.join(OPENCODE_ARCHIVE).display()
                ),
                format!(
                    "images import {}",
                    root.join(PLAYWRIGHT_ARCHIVE).display()
                ),
            ]
        );
        assert!(root.join(OPENCODE_ARCHIVE).is_absolute());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_archive_fails_before_invoking_ctr() {
        let dir = temp_dir("missing");
        let root = dir.join("deployment");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(OPENCODE_ARCHIVE), b"opencode").unwrap();
        let marker = dir.join("ctr-ran");
        let shim = write_shim(
            &dir,
            &format!(
                "#!/bin/sh\n\
                 touch '{}'\n\
                 exit 0\n",
                marker.display()
            ),
        );

        let error = importer(&shim).run(&root).unwrap_err();

        let missing = root.join(PLAYWRIGHT_ARCHIVE);
        assert!(error.contains("missing container image archive"), "{error}");
        assert!(error.contains(&missing.display().to_string()), "{error}");
        assert!(!marker.exists(), "ctr ran despite a missing archive");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn non_file_archive_fails_before_invoking_ctr() {
        let dir = temp_dir("nonfile");
        let root = dir.join("deployment");
        std::fs::create_dir_all(root.join(OPENCODE_ARCHIVE)).unwrap();
        std::fs::write(root.join(PLAYWRIGHT_ARCHIVE), b"playwright").unwrap();
        let marker = dir.join("ctr-ran");
        let shim = write_shim(
            &dir,
            &format!(
                "#!/bin/sh\n\
                 touch '{}'\n\
                 exit 0\n",
                marker.display()
            ),
        );

        let error = importer(&shim).run(&root).unwrap_err();

        assert!(error.contains("is not a regular file"), "{error}");
        assert!(error.contains(OPENCODE_ARCHIVE), "{error}");
        assert!(!marker.exists(), "ctr ran despite a non-file archive");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nonzero_exit_reports_status_output_archive_and_command() {
        let dir = temp_dir("nonzero");
        let root = dir.join("deployment");
        std::fs::create_dir_all(&root).unwrap();
        write_archives(&root);
        let shim = write_shim(
            &dir,
            "#!/bin/sh\n\
             printf 'partial progress\\n'\n\
             printf 'import exploded\\n' >&2\n\
             exit 5\n",
        );

        let error = importer(&shim).run(&root).unwrap_err();

        assert!(error.contains(OPENCODE_ARCHIVE), "{error}");
        assert!(error.contains("images import"), "{error}");
        assert!(error.contains("exit status 5"), "{error}");
        assert!(error.contains("stderr: import exploded"), "{error}");
        assert!(error.contains("stdout: partial progress"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_ctr_reports_spawn_error() {
        let dir = temp_dir("noctr");
        let root = dir.join("deployment");
        std::fs::create_dir_all(&root).unwrap();
        write_archives(&root);
        let missing = dir.join("does-not-exist").join("ctr");

        let error = ImageImporter::new(&missing).run(&root).unwrap_err();

        assert!(error.contains("spawn"), "{error}");
        assert!(error.contains("images import"), "{error}");
        assert!(error.contains(OPENCODE_ARCHIVE), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn timeout_is_bounded_and_reported() {
        let dir = temp_dir("timeout");
        let root = dir.join("deployment");
        std::fs::create_dir_all(&root).unwrap();
        write_archives(&root);
        let shim = write_shim(&dir, "#!/bin/sh\nexec sleep 5\n");
        let mut importer = ImageImporter::new(&shim);
        importer.timeout = Duration::from_millis(200);

        let start = Instant::now();
        let error = importer.run(&root).unwrap_err();
        let elapsed = start.elapsed();

        assert!(error.contains("timed out"), "{error}");
        assert!(error.contains("images import"), "{error}");
        assert!(error.contains(OPENCODE_ARCHIVE), "{error}");
        assert!(elapsed < Duration::from_secs(3), "elapsed: {elapsed:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
