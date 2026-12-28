use crate::process::{describe_streams, run_bounded, status_suffix};
use deploy_api::{log_info, register_check, DeployContext, Logger};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const OPENCODE_ARCHIVE: &str = "opencode-container.tar";
pub const OPENCODE_IMAGE: &str = "harness/opencode:latest";
pub const DASHBOARD_ARCHIVE: &str = "dashboard-container.tar";
pub const DASHBOARD_IMAGE: &str = "harness/dashboard:latest";
pub const IMPORT_IMAGES: [(&str, &str); 2] = [
    (OPENCODE_ARCHIVE, OPENCODE_IMAGE),
    (DASHBOARD_ARCHIVE, DASHBOARD_IMAGE),
];
pub const DEFAULT_IMPORT_TIMEOUT: Duration = Duration::from_secs(600);
const TAG_TIMEOUT: Duration = Duration::from_secs(30);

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
        for (archive_path, short_ref) in archives {
            self.import_archive(&archive_path)?;
            self.ensure_short_tag(short_ref)?;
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

    fn list_images(&self) -> Result<String, String> {
        let args = vec![
            "images".to_string(),
            "ls".to_string(),
            "-q".to_string(),
        ];
        let command = format!("{} {}", self.ctr.display(), args.join(" "));
        let output = run_bounded(&self.ctr, &args, TAG_TIMEOUT).map_err(|error| {
            format!("could not list containerd images with `{command}`: {error}")
        })?;
        if !output.success() {
            return Err(format!(
                "`{command}` failed{}: {}",
                status_suffix(output.code),
                describe_streams(&output)
            ));
        }
        Ok(output.stdout)
    }

    fn ensure_short_tag(&self, short_ref: &str) -> Result<(), String> {
        let listed = self.list_images()?;
        let stored_ref = listed
            .lines()
            .map(str::trim)
            .find(|line| {
                !line.is_empty()
                    && (*line == short_ref || line.ends_with(&format!("/{short_ref}")))
            })
            .map(str::to_string)
            .ok_or_else(|| {
                format!(
                    "container image import did not produce an image matching {short_ref}; \
                     `ctr images ls -q` output: {}",
                    display_list(&listed)
                )
            })?;
        if stored_ref == short_ref {
            return Ok(());
        }
        self.tag_image(&stored_ref, short_ref)?;
        let verified = self.list_images()?;
        if !verified.lines().map(str::trim).any(|line| line == short_ref) {
            return Err(format!(
                "container image short tag {short_ref} was not visible after tagging {stored_ref}; \
                 `ctr images ls -q` output: {}",
                display_list(&verified)
            ));
        }
        log_info!(
            Logger::new(),
            "tagged container image {} as {}",
            stored_ref,
            short_ref
        );
        Ok(())
    }

    fn tag_image(&self, source: &str, target: &str) -> Result<(), String> {
        let local_args = vec![
            "images".to_string(),
            "tag".to_string(),
            "--local".to_string(),
            "--skip-reference-check".to_string(),
            "--force".to_string(),
            source.to_string(),
            target.to_string(),
        ];
        let local_command = format!("{} {}", self.ctr.display(), local_args.join(" "));
        let local = run_bounded(&self.ctr, &local_args, TAG_TIMEOUT).map_err(|error| {
            format!("tag container image {source} as {target} failed: `{local_command}`: {error}")
        })?;
        if local.success() {
            return Ok(());
        }
        let fallback_args = vec![
            "images".to_string(),
            "tag".to_string(),
            "--force".to_string(),
            source.to_string(),
            target.to_string(),
        ];
        let fallback_command = format!("{} {}", self.ctr.display(), fallback_args.join(" "));
        let fallback = run_bounded(&self.ctr, &fallback_args, TAG_TIMEOUT).map_err(|error| {
            format!("tag container image {source} as {target} failed: `{fallback_command}`: {error}")
        })?;
        if !fallback.success() {
            return Err(format!(
                "tag container image {source} as {target} failed: `{local_command}` failed{}: {}; \
                 fallback `{fallback_command}` failed{}: {}",
                status_suffix(local.code),
                describe_streams(&local),
                status_suffix(fallback.code),
                describe_streams(&fallback)
            ));
        }
        Ok(())
    }
}

fn display_list(list: &str) -> &str {
    let trimmed = list.trim();
    if trimmed.is_empty() {
        "<empty>"
    } else {
        trimmed
    }
}

fn resolve_archives(deployment_root: &Path) -> Result<Vec<(PathBuf, &'static str)>, String> {
    let mut paths = Vec::with_capacity(IMPORT_IMAGES.len());
    for (archive, short_ref) in IMPORT_IMAGES {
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
        paths.push((path, short_ref));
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
        std::fs::write(root.join(DASHBOARD_ARCHIVE), b"dashboard").unwrap();
    }

    fn importer(shim: &Path) -> ImageImporter {
        let mut importer = ImageImporter::new(shim);
        importer.timeout = Duration::from_secs(5);
        importer
    }

    #[test]
    fn imports_deployment_archive_and_creates_short_tag_aliases() {
        let dir = temp_dir("success");
        let root = dir.join("deployment");
        std::fs::create_dir_all(&root).unwrap();
        write_archives(&root);
        let log = dir.join("invocations");
        let state = dir.join("short-tags");
        let shim = write_shim(
            &dir,
            &format!(
                "#!/bin/sh\n\
                 if [ \"$1\" = images ] && [ \"$2\" = import ]; then\n\
                   printf '%s\\n' \"$*\" >> '{log}'\n\
                   exit 0\n\
                 fi\n\
                 if [ \"$1\" = images ] && [ \"$2\" = ls ]; then\n\
                   printf 'docker.io/harness/opencode:latest\\n'\n\
                   printf 'docker.io/harness/dashboard:latest\\n'\n\
                   [ -f '{state}' ] && cat '{state}'\n\
                   exit 0\n\
                 fi\n\
                 if [ \"$1\" = images ] && [ \"$2\" = tag ]; then\n\
                   printf '%s\\n' \"$*\" >> '{log}'\n\
                   for last; do :; done\n\
                   printf '%s\\n' \"$last\" >> '{state}'\n\
                   exit 0\n\
                 fi\n\
                 exit 1\n",
                log = log.display(),
                state = state.display()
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
                "images tag --local --skip-reference-check --force docker.io/harness/opencode:latest harness/opencode:latest".to_string(),
                format!(
                    "images import {}",
                    root.join(DASHBOARD_ARCHIVE).display()
                ),
                "images tag --local --skip-reference-check --force docker.io/harness/dashboard:latest harness/dashboard:latest".to_string(),
            ]
        );
        assert!(root.join(OPENCODE_ARCHIVE).is_absolute());
        assert!(root.join(DASHBOARD_ARCHIVE).is_absolute());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_archive_fails_before_invoking_ctr() {
        let dir = temp_dir("missing");
        let root = dir.join("deployment");
        std::fs::create_dir_all(&root).unwrap();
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

        let missing = root.join(OPENCODE_ARCHIVE);
        assert!(error.contains("missing container image archive"), "{error}");
        assert!(error.contains(&missing.display().to_string()), "{error}");
        assert!(!marker.exists(), "ctr ran despite a missing archive");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_dashboard_archive_fails_before_invoking_ctr() {
        let dir = temp_dir("missing-dashboard");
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

        let missing = root.join(DASHBOARD_ARCHIVE);
        assert!(error.contains("missing container image archive"), "{error}");
        assert!(error.contains(&missing.display().to_string()), "{error}");
        assert!(!marker.exists(), "ctr ran despite a missing dashboard archive");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn non_file_archive_fails_before_invoking_ctr() {
        let dir = temp_dir("nonfile");
        let root = dir.join("deployment");
        std::fs::create_dir_all(root.join(OPENCODE_ARCHIVE)).unwrap();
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

    #[test]
    fn falls_back_to_portable_tag_command_when_local_flags_fail() {
        let dir = temp_dir("tagfallback");
        let root = dir.join("deployment");
        std::fs::create_dir_all(&root).unwrap();
        write_archives(&root);
        let log = dir.join("invocations");
        let state = dir.join("short-tags");
        let shim = write_shim(
            &dir,
            &format!(
                "#!/bin/sh\n\
                 if [ \"$1\" = images ] && [ \"$2\" = import ]; then\n\
                   printf '%s\\n' \"$*\" >> '{log}'\n\
                   exit 0\n\
                 fi\n\
                 if [ \"$1\" = images ] && [ \"$2\" = ls ]; then\n\
                   printf 'docker.io/harness/opencode:latest\\n'\n\
                   printf 'docker.io/harness/dashboard:latest\\n'\n\
                   [ -f '{state}' ] && cat '{state}'\n\
                   exit 0\n\
                 fi\n\
                 if [ \"$1\" = images ] && [ \"$2\" = tag ]; then\n\
                   printf '%s\\n' \"$*\" >> '{log}'\n\
                   [ \"$3\" = --local ] && exit 2\n\
                   for last; do :; done\n\
                   printf '%s\\n' \"$last\" >> '{state}'\n\
                   exit 0\n\
                 fi\n\
                 exit 1\n",
                log = log.display(),
                state = state.display()
            ),
        );

        importer(&shim).run(&root).unwrap();

        let recorded = std::fs::read_to_string(&log).unwrap();
        assert!(
            recorded.contains(
                "images tag --local --skip-reference-check --force docker.io/harness/opencode:latest harness/opencode:latest"
            ),
            "{recorded}"
        );
        assert!(
            recorded.contains(
                "images tag --force docker.io/harness/opencode:latest harness/opencode:latest"
            ),
            "{recorded}"
        );
        assert!(
            recorded.contains(
                "images tag --local --skip-reference-check --force docker.io/harness/dashboard:latest harness/dashboard:latest"
            ),
            "{recorded}"
        );
        assert!(
            recorded.contains(
                "images tag --force docker.io/harness/dashboard:latest harness/dashboard:latest"
            ),
            "{recorded}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_stored_image_after_import_fails_loudly() {
        let dir = temp_dir("nostored");
        let root = dir.join("deployment");
        std::fs::create_dir_all(&root).unwrap();
        write_archives(&root);
        let shim = write_shim(
            &dir,
            "#!/bin/sh\n\
             if [ \"$1\" = images ] && [ \"$2\" = import ]; then exit 0; fi\n\
             if [ \"$1\" = images ] && [ \"$2\" = ls ]; then exit 0; fi\n\
             exit 1\n",
        );

        let error = importer(&shim).run(&root).unwrap_err();

        assert!(
            error.contains("did not produce an image matching harness/opencode:latest"),
            "{error}"
        );
        assert!(error.contains("<empty>"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_short_tag_after_tagging_fails_loudly() {
        let dir = temp_dir("shorttagverify");
        let root = dir.join("deployment");
        std::fs::create_dir_all(&root).unwrap();
        write_archives(&root);
        let shim = write_shim(
            &dir,
            "#!/bin/sh\n\
             if [ \"$1\" = images ] && [ \"$2\" = import ]; then exit 0; fi\n\
             if [ \"$1\" = images ] && [ \"$2\" = ls ]; then\n\
               printf 'docker.io/harness/opencode:latest\\n'\n\
               exit 0\n\
             fi\n\
             if [ \"$1\" = images ] && [ \"$2\" = tag ]; then exit 0; fi\n\
             exit 1\n",
        );

        let error = importer(&shim).run(&root).unwrap_err();

        assert!(
            error.contains(
                "short tag harness/opencode:latest was not visible after tagging docker.io/harness/opencode:latest"
            ),
            "{error}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tag_failure_reports_both_command_errors() {
        let dir = temp_dir("tagfail");
        let root = dir.join("deployment");
        std::fs::create_dir_all(&root).unwrap();
        write_archives(&root);
        let shim = write_shim(
            &dir,
            "#!/bin/sh\n\
             if [ \"$1\" = images ] && [ \"$2\" = import ]; then exit 0; fi\n\
             if [ \"$1\" = images ] && [ \"$2\" = ls ]; then\n\
               printf 'docker.io/harness/opencode:latest\\n'\n\
               exit 0\n\
             fi\n\
             if [ \"$1\" = images ] && [ \"$2\" = tag ]; then\n\
               printf 'tag denied\\n' >&2\n\
               exit 3\n\
             fi\n\
             exit 1\n",
        );

        let error = importer(&shim).run(&root).unwrap_err();

        assert!(
            error.contains(
                "tag container image docker.io/harness/opencode:latest as harness/opencode:latest failed"
            ),
            "{error}"
        );
        assert!(error.contains("exit status 3"), "{error}");
        assert!(error.contains("stderr: tag denied"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
