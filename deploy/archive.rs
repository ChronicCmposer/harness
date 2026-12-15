use flate2::read::GzDecoder;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use tar::Archive;

pub fn validate_relative_path(path: &Path, what: &str) -> Result<PathBuf, String> {
    if path.is_absolute() {
        return Err(format!("{what} must be relative: {}", path.display()));
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => normalized.push(part),
            _ => {
                return Err(format!(
                    "{what} contains unsafe path component: {}",
                    path.display()
                ))
            }
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err(format!("{what} must not be empty: {}", path.display()));
    }
    Ok(normalized)
}

fn validate_symlink_target(entry_path: &Path, target: &Path) -> Result<(), String> {
    if target.is_absolute() {
        return Err(format!(
            "archive symlink {} points to absolute target {}",
            entry_path.display(),
            target.display()
        ));
    }
    let mut depth: i64 = entry_path
        .parent()
        .map(|parent| parent.components().count() as i64)
        .unwrap_or(0);
    for component in target.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(_) => depth += 1,
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return Err(format!(
                        "archive symlink {} escapes archive root: {}",
                        entry_path.display(),
                        target.display()
                    ));
                }
            }
            _ => {
                return Err(format!(
                    "archive symlink {} has unsafe target: {}",
                    entry_path.display(),
                    target.display()
                ))
            }
        }
    }
    Ok(())
}

pub fn extract_plugin_archive(
    archive_path: &Path,
    staging_root: &Path,
) -> Result<Vec<String>, String> {
    let file = std::fs::File::open(archive_path)
        .map_err(|error| format!("open {}: {error}", archive_path.display()))?;
    let decoder = GzDecoder::new(file);
    let mut archive = Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|error| format!("read tar {}: {error}", archive_path.display()))?;
    let mut paths = Vec::new();
    std::fs::create_dir_all(staging_root)
        .map_err(|error| format!("create {}: {error}", staging_root.display()))?;
    for entry in entries {
        let mut entry = entry
            .map_err(|error| format!("tar entry in {}: {error}", archive_path.display()))?;
        let raw_path = entry
            .path()
            .map_err(|error| format!("tar path in {}: {error}", archive_path.display()))?
            .into_owned();
        let entry_type = entry.header().entry_type();
        let is_dir = entry_type.is_dir();
        if is_dir
            && (raw_path.as_os_str() == "."
                || raw_path == Path::new("./")
                || raw_path.as_os_str().is_empty())
        {
            continue;
        }
        let path = validate_relative_path(&raw_path, "archive entry")?;
        if !(entry_type.is_file() || is_dir || entry_type.is_symlink()) {
            return Err(format!(
                "unsupported tar entry type for {} in {}",
                raw_path.display(),
                archive_path.display()
            ));
        }
        if entry_type.is_symlink() {
            let target = entry
                .link_name()
                .map_err(|error| {
                    format!(
                        "read symlink target for {} in {}: {error}",
                        raw_path.display(),
                        archive_path.display()
                    )
                })?
                .ok_or_else(|| {
                    format!(
                        "symlink {} in {} has no target",
                        raw_path.display(),
                        archive_path.display()
                    )
                })?;
            validate_symlink_target(&path, &target)?;
        }
        entry.unpack_in(staging_root).map_err(|error| {
            format!(
                "unpack {} from {}: {error}",
                raw_path.display(),
                archive_path.display()
            )
        })?;
        if !is_dir {
            paths.push(path.to_string_lossy().replace('\\', "/"));
        }
    }
    paths.sort();
    Ok(paths)
}

pub fn compare_sorted_paths(
    expected: &[String],
    actual: &[String],
    plugin_name: &str,
) -> Result<(), String> {
    let mut expected = expected.to_vec();
    expected.sort();
    let mut actual = actual.to_vec();
    actual.sort();
    if expected == actual {
        return Ok(());
    }
    let missing: Vec<&String> = expected.iter().filter(|p| !actual.contains(p)).collect();
    let extra: Vec<&String> = actual.iter().filter(|p| !expected.contains(p)).collect();
    Err(format!(
        "plugin {plugin_name} archive paths disagree with index (missing={missing:?}, extra={extra:?})"
    ))
}

pub fn first_bytes_file(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let mut file = std::fs::File::open(path)
        .map_err(|error| format!("open {}: {error}", path.display()))?;
    let mut buf = vec![0u8; limit];
    let mut filled = 0;
    while filled < limit {
        match file.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(error) => return Err(format!("read {}: {error}", path.display())),
        }
    }
    buf.truncate(filled);
    Ok(buf)
}

pub fn files_equal(a: &Path, b: &Path) -> Result<bool, String> {
    let meta_a = std::fs::metadata(a).map_err(|e| format!("stat {}: {e}", a.display()))?;
    let meta_b = std::fs::metadata(b).map_err(|e| format!("stat {}: {e}", b.display()))?;
    if meta_a.len() != meta_b.len() {
        return Ok(false);
    }
    let mut fa = std::fs::File::open(a).map_err(|e| format!("open {}: {e}", a.display()))?;
    let mut fb = std::fs::File::open(b).map_err(|e| format!("open {}: {e}", b.display()))?;
    let mut ba = [0u8; 64 * 1024];
    let mut bb = [0u8; 64 * 1024];
    loop {
        let na = fa
            .read(&mut ba)
            .map_err(|e| format!("read {}: {e}", a.display()))?;
        let nb = fb
            .read(&mut bb)
            .map_err(|e| format!("read {}: {e}", b.display()))?;
        if na != nb {
            return Ok(false);
        }
        if na == 0 {
            return Ok(true);
        }
        if ba[..na] != bb[..nb] {
            return Ok(false);
        }
    }
}

pub fn looks_binary(path: &Path) -> Result<bool, String> {
    Ok(first_bytes_file(path, 8192)?.contains(&0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_relative_paths_and_normalizes_dot_segments() {
        assert_eq!(
            validate_relative_path(Path::new("./a/./b"), "entry").unwrap(),
            PathBuf::from("a/b")
        );
        assert!(validate_relative_path(Path::new("../a"), "entry").is_err());
        assert!(validate_relative_path(Path::new("/a"), "entry").is_err());
        assert!(validate_relative_path(Path::new("."), "entry").is_err());
    }

    #[test]
    fn rejects_escaping_symlink_targets() {
        assert!(validate_symlink_target(Path::new("a/link"), Path::new("../b")).is_ok());
        assert!(validate_symlink_target(Path::new("link"), Path::new("../outside")).is_err());
        assert!(validate_symlink_target(Path::new("a/link"), Path::new("/etc/passwd")).is_err());
    }
}
