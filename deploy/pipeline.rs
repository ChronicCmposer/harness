use crate::archive;
use crate::cli::Cli;
use crate::index::{self, PluginEntry};
use crate::sha256;
use crate::staging::Stager;
use deploy_api::{log_debug, log_error, log_info, DeployCheck, DeployContext, Logger};
use std::collections::BTreeSet;
use std::path::Path;

pub fn stage_deployment(cli: &Cli, logger: &Logger) -> Result<usize, String> {
    prepare_directory(&cli.plugin_dir, "plugin directory", logger)?;
    prepare_directory(&cli.config_dir, "config directory", logger)?;

    let entries = load_verified_index(&cli.deployment_root, logger)?;
    let mut stager = Stager::new()?;
    stage_plugins(&mut stager, &cli.deployment_root, &cli.plugin_dir, &entries, logger)?;
    stage_config(&mut stager, &cli.deployment_root, &cli.config_dir, logger)?;
    stager.resolve_text_conflicts(cli.merge_tool.as_deref(), logger)?;
    stager.apply(logger)?;
    Ok(entries.len())
}

pub fn run_checks(
    checks: &[&'static DeployCheck],
    context: &DeployContext,
    logger: &Logger,
) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for check in checks {
        if !seen.insert(check.id) {
            return Err(format!("duplicate deploy check id {:?}", check.id));
        }
    }

    let mut failures = 0;
    for check in checks {
        match (check.run)(context, logger) {
            Ok(()) => log_info!(logger, "check {}: ok", check.id),
            Err(error) => {
                log_error!(logger, "check {}: {error}", check.id);
                failures += 1;
            }
        }
    }
    if failures > 0 {
        return Err(format!("{failures} deploy check(s) failed"));
    }
    if checks.is_empty() {
        log_debug!(logger, "no deploy checks registered");
    } else {
        log_info!(logger, "all {} deploy check(s) passed", checks.len());
    }
    Ok(())
}

fn prepare_directory(path: &Path, label: &str, logger: &Logger) -> Result<(), String> {
    std::fs::create_dir_all(path)
        .map_err(|error| format!("create {label} {}: {error}", path.display()))?;
    let resolved = std::fs::canonicalize(path)
        .map_err(|error| format!("resolve {label} {}: {error}", path.display()))?;
    log_info!(logger, "{label}: {}", resolved.display());
    Ok(())
}

fn load_verified_index(
    deployment_root: &Path,
    logger: &Logger,
) -> Result<Vec<PluginEntry>, String> {
    let index_path = deployment_root.join("plugins").join("index.json");
    log_debug!(logger, "loading plugin index {}", index_path.display());
    let mut entries = index::parse_index(&index_path)?;
    verify_index(deployment_root, &entries, logger)?;
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(entries)
}

fn verify_index(
    deployment_root: &Path,
    entries: &[PluginEntry],
    logger: &Logger,
) -> Result<(), String> {
    let plugins_root = deployment_root.join("plugins");
    let canonical_root = std::fs::canonicalize(&plugins_root)
        .map_err(|error| format!("resolve plugin directory {}: {error}", plugins_root.display()))?;
    let mut seen_names = BTreeSet::new();
    let mut represented_archives = BTreeSet::new();

    for entry in entries {
        validate_plugin_name(&entry.name)?;
        if !seen_names.insert(entry.name.clone()) {
            return Err(format!("duplicate plugin name {:?} in index", entry.name));
        }
        let archive_relative =
            archive::validate_relative_path(Path::new(&entry.archive), "plugin archive path")?;
        for indexed_path in &entry.paths {
            archive::validate_relative_path(Path::new(indexed_path), "plugin index path")?;
        }

        let archive_path = plugins_root.join(&archive_relative);
        let canonical_archive = std::fs::canonicalize(&archive_path).map_err(|error| {
            format!(
                "resolve plugin {} archive {}: {error}",
                entry.name,
                archive_path.display()
            )
        })?;
        if !canonical_archive.starts_with(&canonical_root) {
            return Err(format!(
                "plugin {} archive escapes plugin directory: {}",
                entry.name, entry.archive
            ));
        }
        let actual_sha = sha256::digest_file(&canonical_archive).map_err(|error| {
            format!(
                "hash plugin {} archive {}: {error}",
                entry.name,
                archive_path.display()
            )
        })?;
        if !actual_sha.eq_ignore_ascii_case(&entry.sha256) {
            return Err(format!(
                "plugin {} archive {} sha256 mismatch: expected {}, got {}",
                entry.name, entry.archive, entry.sha256, actual_sha
            ));
        }
        represented_archives.insert(archive_relative.to_string_lossy().replace('\\', "/"));
        log_debug!(logger, "verified plugin {} archive {}", entry.name, entry.archive);
    }

    let read_dir = std::fs::read_dir(&plugins_root)
        .map_err(|error| format!("read plugin directory {}: {error}", plugins_root.display()))?;
    for child in read_dir {
        let child = child
            .map_err(|error| format!("read plugin directory {}: {error}", plugins_root.display()))?;
        let name = child.file_name();
        let name = name.to_string_lossy();
        if !name.ends_with(".tar.gz") {
            continue;
        }
        let file_type = child
            .file_type()
            .map_err(|error| format!("stat plugin archive {}: {error}", child.path().display()))?;
        if !file_type.is_file() {
            continue;
        }
        if !represented_archives.contains(name.as_ref()) {
            return Err(format!(
                "plugin archive {} is present in {} but missing from index",
                name,
                plugins_root.display()
            ));
        }
    }
    Ok(())
}

fn validate_plugin_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
    {
        return Err(format!("invalid plugin name {name:?}"));
    }
    Ok(())
}

fn stage_plugins(
    stager: &mut Stager,
    deployment_root: &Path,
    plugin_dir: &Path,
    entries: &[PluginEntry],
    logger: &Logger,
) -> Result<(), String> {
    let plugins_root = deployment_root.join("plugins");
    for entry in entries {
        let archive_path = plugins_root.join(&entry.archive);
        let staging_root = stager
            .temp_path()
            .join("extracted")
            .join(&entry.name);
        let extracted = archive::extract_plugin_archive(&archive_path, &staging_root)?;
        archive::compare_sorted_paths(&entry.paths, &extracted, &entry.name)?;
        let destination = plugin_dir.join(&entry.name);
        log_debug!(
            logger,
            "staging plugin {} from {} into {}",
            entry.name,
            archive_path.display(),
            destination.display()
        );
        stager.stage_tree(
            &staging_root,
            &destination,
            logger,
            &format!("plugin {}", entry.name),
        )?;
    }
    Ok(())
}

fn stage_config(
    stager: &mut Stager,
    deployment_root: &Path,
    config_dir: &Path,
    logger: &Logger,
) -> Result<(), String> {
    let config_root = deployment_root.join("config");
    let metadata = match std::fs::metadata(&config_root) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            log_debug!(
                logger,
                "no config directory at {}; skipping",
                config_root.display()
            );
            return Ok(());
        }
        Err(error) => {
            return Err(format!("stat config directory {}: {error}", config_root.display()));
        }
    };
    if !metadata.is_dir() {
        return Err(format!(
            "expected config directory at {} but found a non-directory",
            config_root.display()
        ));
    }
    log_debug!(
        logger,
        "staging config from {} into {}",
        config_root.display(),
        config_dir.display()
    );
    stager.stage_tree(&config_root, config_dir, logger, "config")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::Cli;
    use deploy_api::LogLevel;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::fs::File;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "harness-pipeline-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn write_archive(path: &Path, files: &[(&str, &[u8])]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let file = File::create(path).unwrap();
        let encoder = GzEncoder::new(file, Compression::default());
        let mut builder = tar::Builder::new(encoder);
        for (name, contents) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(contents.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append_data(&mut header, name, *contents).unwrap();
        }
        let encoder = builder.into_inner().unwrap();
        encoder.finish().unwrap();
    }

    fn write_index(deployment_root: &Path, entries: &[(&str, &str, &[&str])]) {
        let plugins_root = deployment_root.join("plugins");
        std::fs::create_dir_all(&plugins_root).unwrap();
        let mut json = String::from("{\"plugins\":[");
        for (index, (name, archive, paths)) in entries.iter().enumerate() {
            if index > 0 {
                json.push(',');
            }
            let archive_path = plugins_root.join(archive);
            let sha = sha256::digest_file(&archive_path).unwrap();
            let path_list: Vec<String> = paths
                .iter()
                .map(|path| format!("\"{path}\""))
                .collect();
            json.push_str(&format!(
                "{{\"name\":\"{name}\",\"archive\":\"{archive}\",\"sha256\":\"{sha}\",\"paths\":[{}]}}",
                path_list.join(",")
            ));
        }
        json.push_str("]}\n");
        std::fs::write(plugins_root.join("index.json"), json).unwrap();
    }

    fn cli_for(root: &Path) -> Cli {
        Cli {
            deployment_root: root.to_path_buf(),
            plugin_dir: root.join("out-plugins"),
            config_dir: root.join("out-config"),
            log_level: LogLevel::Info,
            merge_tool: None,
        }
    }

    fn ok_check(_: &DeployContext, _: &Logger) -> Result<(), String> {
        Ok(())
    }

    fn failing_check(_: &DeployContext, _: &Logger) -> Result<(), String> {
        Err("boom".to_string())
    }

    static CHECK_OK: DeployCheck = DeployCheck {
        id: "ok",
        run: ok_check,
    };
    static CHECK_FAIL: DeployCheck = DeployCheck {
        id: "fail",
        run: failing_check,
    };
    static CHECK_DUP_A: DeployCheck = DeployCheck {
        id: "dup",
        run: ok_check,
    };
    static CHECK_DUP_B: DeployCheck = DeployCheck {
        id: "dup",
        run: ok_check,
    };

    #[test]
    fn stages_verified_plugins_and_config() {
        let root = temp_dir("stage");
        let archive = root.join("plugins/current-time.tar.gz");
        write_archive(&archive, &[("index.ts", b"export default 1\n")]);
        write_index(
            &root,
            &[("current-time", "current-time.tar.gz", &["index.ts"])],
        );
        let config = root.join("config");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("direnv.toml"), b"load_dotenv = true\n").unwrap();

        let cli = cli_for(&root);
        let logger = Logger::new();
        let count = stage_deployment(&cli, &logger).unwrap();
        assert_eq!(count, 1);
        assert_eq!(
            std::fs::read(cli.plugin_dir.join("current-time/index.ts")).unwrap(),
            b"export default 1\n"
        );
        assert_eq!(
            std::fs::read(cli.config_dir.join("direnv.toml")).unwrap(),
            b"load_dotenv = true\n"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_bad_archives_and_index_entries() {
        let root = temp_dir("verify");
        let plugins_root = root.join("plugins");
        std::fs::create_dir_all(&plugins_root).unwrap();
        write_archive(&plugins_root.join("a.tar.gz"), &[("index.ts", b"a")]);
        write_archive(&plugins_root.join("extra.tar.gz"), &[("index.ts", b"b")]);
        write_index(&root, &[("a", "a.tar.gz", &["index.ts"])]);

        let logger = Logger::new();
        assert!(
            load_verified_index(&root, &logger)
                .unwrap_err()
                .contains("missing from index")
        );

        std::fs::remove_file(plugins_root.join("extra.tar.gz")).unwrap();
        let mut entries = load_verified_index(&root, &logger).unwrap();
        entries[0].paths = vec!["other.ts".to_string()];
        let mut stager = Stager::new().unwrap();
        let error = stage_plugins(&mut stager, &root, &root.join("out"), &entries, &logger)
            .unwrap_err();
        assert!(error.contains("paths disagree"), "{error}");

        let entries = index::parse_index(&plugins_root.join("index.json")).unwrap();
        let traversing = vec![PluginEntry {
            name: "a".to_string(),
            archive: "../a.tar.gz".to_string(),
            sha256: entries[0].sha256.clone(),
            paths: entries[0].paths.clone(),
        }];
        assert!(verify_index(&root, &traversing, &logger).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_bad_sha256_and_missing_config_type_errors() {
        let root = temp_dir("badsha");
        let plugins_root = root.join("plugins");
        std::fs::create_dir_all(&plugins_root).unwrap();
        write_archive(&plugins_root.join("a.tar.gz"), &[("index.ts", b"a")]);
        write_index(&root, &[("a", "a.tar.gz", &["index.ts"])]);
        let mut entries = index::parse_index(&plugins_root.join("index.json")).unwrap();
        entries[0].sha256 = "0".repeat(64);
        let logger = Logger::new();
        assert!(
            verify_index(&root, &entries, &logger)
                .unwrap_err()
                .contains("sha256 mismatch")
        );

        let root2 = temp_dir("configtype");
        let plugins_root = root2.join("plugins");
        std::fs::create_dir_all(&plugins_root).unwrap();
        write_archive(&plugins_root.join("a.tar.gz"), &[("index.ts", b"a")]);
        write_index(&root2, &[("a", "a.tar.gz", &["index.ts"])]);
        std::fs::write(root2.join("config"), b"not a directory").unwrap();
        let cli = cli_for(&root2);
        assert!(
            stage_deployment(&cli, &logger)
                .unwrap_err()
                .contains("non-directory")
        );
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&root2);
    }

    #[test]
    fn check_runner_reports_failures_and_duplicates() {
        let root = temp_dir("checks");
        let logger = Logger::new();
        let context = DeployContext::new(
            root.clone(),
            root.join("plugins"),
            root.join("config"),
        );
        let ok = [&CHECK_OK];
        assert!(run_checks(&ok, &context, &logger).is_ok());

        let failed = [&CHECK_OK, &CHECK_FAIL];
        let error = run_checks(&failed, &context, &logger).unwrap_err();
        assert!(error.contains("1 deploy check(s) failed"), "{error}");

        let duplicate = [&CHECK_DUP_A, &CHECK_DUP_B];
        let error = run_checks(&duplicate, &context, &logger).unwrap_err();
        assert!(error.contains("duplicate deploy check id"), "{error}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_unsafe_plugin_names() {
        assert!(validate_plugin_name("current-time").is_ok());
        assert!(validate_plugin_name("../escape").is_err());
        assert!(validate_plugin_name("a/b").is_err());
        assert!(validate_plugin_name(".").is_err());
        assert!(validate_plugin_name("").is_err());
    }

    #[test]
    fn stage_config_skips_absent_directory_and_preserves_modes() {
        let root = temp_dir("config");
        let config_source = root.join("config");
        std::fs::create_dir_all(&config_source).unwrap();
        let script = config_source.join("bin/tool.sh");
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        std::fs::write(&script, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let config_dir = root.join("out-config");
        std::fs::create_dir_all(&config_dir).unwrap();
        let logger = Logger::new();
        let mut stager = Stager::new().unwrap();
        stage_config(&mut stager, &root, &config_dir, &logger).unwrap();
        stager.apply(&logger).unwrap();
        let mode = std::fs::metadata(config_dir.join("bin/tool.sh"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o755);

        let empty_root = temp_dir("emptyconfig");
        let empty_config = empty_root.join("out-config");
        std::fs::create_dir_all(&empty_config).unwrap();
        let mut stager = Stager::new().unwrap();
        stage_config(&mut stager, &empty_root, &empty_config, &logger).unwrap();
        stager.apply(&logger).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&empty_root);
    }
}
