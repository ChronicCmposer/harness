use crate::archive;
use crate::merge::{resolve_merge_tool, run_merge_tool};
use deploy_api::Logger;
use std::io::IsTerminal;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new() -> Result<Self, String> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "harness-deploy-{}-{nanos}-{counter}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path)
            .map_err(|error| format!("create temp dir {}: {error}", path.display()))?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntryKind {
    File,
    Symlink,
}

struct Pending {
    source: PathBuf,
    dest: PathBuf,
    kind: EntryKind,
    mode: Option<u32>,
    binary_overwrite: bool,
}

struct TextConflict {
    dest: PathBuf,
    old: PathBuf,
    new: PathBuf,
    merged: PathBuf,
    mode: Option<u32>,
}

pub struct Stager {
    temp: TempDir,
    pending: Vec<Pending>,
    conflicts: Vec<TextConflict>,
    conflict_counter: usize,
}

impl Stager {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            temp: TempDir::new()?,
            pending: Vec::new(),
            conflicts: Vec::new(),
            conflict_counter: 0,
        })
    }

    pub fn temp_path(&self) -> &Path {
        self.temp.path()
    }

    pub fn stage_tree(
        &mut self,
        source_root: &Path,
        dest_root: &Path,
        log: &Logger,
        label: &str,
    ) -> Result<(), String> {
        let mut entries = Vec::new();
        collect_entries(source_root, source_root, &mut entries)?;
        entries.sort();
        log.debug(format_args!(
            "staging {label}: {} entries from {} into {}",
            entries.len(),
            source_root.display(),
            dest_root.display()
        ));
        for rel in entries {
            self.stage_entry(source_root, dest_root, &rel, log)?;
        }
        Ok(())
    }

    fn stage_entry(
        &mut self,
        source_root: &Path,
        dest_root: &Path,
        rel: &Path,
        log: &Logger,
    ) -> Result<(), String> {
        let source = source_root.join(rel);
        let dest = dest_root.join(rel);
        let source_meta = std::fs::symlink_metadata(&source)
            .map_err(|error| format!("stat {}: {error}", source.display()))?;
        let source_is_symlink = source_meta.file_type().is_symlink();
        let dest_meta = match std::fs::symlink_metadata(&dest) {
            Ok(meta) => Some(meta),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(format!("stat {}: {error}", dest.display())),
        };

        if source_is_symlink {
            let target = std::fs::read_link(&source)
                .map_err(|error| format!("readlink {}: {error}", source.display()))?;
            validate_symlink_target(dest_root, &dest, &target)?;
            if let Some(meta) = &dest_meta {
                if !meta.file_type().is_symlink() {
                    return Err(format!(
                        "type conflict at {}: source is a symlink, destination is not",
                        dest.display()
                    ));
                }
                let old_target = std::fs::read_link(&dest)
                    .map_err(|error| format!("readlink {}: {error}", dest.display()))?;
                if old_target == target {
                    return Ok(());
                }
            }
            self.pending.push(Pending {
                source,
                dest,
                kind: EntryKind::Symlink,
                mode: None,
                binary_overwrite: true,
            });
            return Ok(());
        }

        if !source_meta.is_file() {
            return Ok(());
        }
        let mode = Some(source_meta.permissions().mode() & 0o7777);
        if let Some(meta) = &dest_meta {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(format!(
                    "type conflict at {}: source is a regular file, destination is not",
                    dest.display()
                ));
            }
            if archive::files_equal(&source, &dest)? {
                log.trace(format_args!("unchanged {}", dest.display()));
                return Ok(());
            }
            if archive::looks_binary(&source)? || archive::looks_binary(&dest)? {
                log.debug(format_args!(
                    "deferring binary overwrite for {}",
                    dest.display()
                ));
                self.pending.push(Pending {
                    source,
                    dest,
                    kind: EntryKind::File,
                    mode,
                    binary_overwrite: true,
                });
                return Ok(());
            }
            let dir = self
                .temp
                .path()
                .join("conflicts")
                .join(self.conflict_counter.to_string());
            self.conflict_counter += 1;
            std::fs::create_dir_all(&dir)
                .map_err(|error| format!("create conflict dir {}: {error}", dir.display()))?;
            let old = dir.join("old");
            let new = dir.join("new");
            let merged = dir.join("merged");
            std::fs::copy(&dest, &old)
                .map_err(|error| format!("copy {}: {error}", dest.display()))?;
            std::fs::copy(&source, &new)
                .map_err(|error| format!("copy {}: {error}", source.display()))?;
            std::fs::copy(&source, &merged)
                .map_err(|error| format!("copy {}: {error}", source.display()))?;
            log.debug(format_args!("text conflict at {}", dest.display()));
            self.conflicts.push(TextConflict {
                dest,
                old,
                new,
                merged,
                mode,
            });
            return Ok(());
        }

        self.pending.push(Pending {
            source,
            dest,
            kind: EntryKind::File,
            mode,
            binary_overwrite: false,
        });
        Ok(())
    }

    #[cfg(test)]
    pub fn has_text_conflicts(&self) -> bool {
        !self.conflicts.is_empty()
    }

    pub fn resolve_text_conflicts(
        &mut self,
        configured_tool: Option<&str>,
        log: &Logger,
    ) -> Result<(), String> {
        if self.conflicts.is_empty() {
            return Ok(());
        }
        if !std::io::stdin().is_terminal() {
            return Err(format!(
                "{} text conflict(s) require interactive merge review, but stdin is not a terminal",
                self.conflicts.len()
            ));
        }
        let tool = resolve_merge_tool(configured_tool)?;
        let conflicts = std::mem::take(&mut self.conflicts);
        for conflict in conflicts {
            log.info(format_args!(
                "reviewing merged file {} (old={}, new={})",
                conflict.dest.display(),
                conflict.old.display(),
                conflict.new.display()
            ));
            run_merge_tool(&tool, &conflict.old, &conflict.new, &conflict.merged)?;
            let result = if tool.uses_merged() {
                conflict.merged
            } else {
                conflict.new
            };
            if !result.exists() {
                return Err(format!(
                    "merge tool did not leave {}",
                    result.display()
                ));
            }
            self.pending.push(Pending {
                source: result,
                dest: conflict.dest,
                kind: EntryKind::File,
                mode: conflict.mode,
                binary_overwrite: false,
            });
        }
        Ok(())
    }

    pub fn apply(self, log: &Logger) -> Result<(), String> {
        let mut text_files = Vec::new();
        let mut binary_files = Vec::new();
        let mut symlinks = Vec::new();
        for pending in self.pending {
            match pending.kind {
                EntryKind::File if pending.binary_overwrite => binary_files.push(pending),
                EntryKind::File => text_files.push(pending),
                EntryKind::Symlink => symlinks.push(pending),
            }
        }
        apply_files(text_files, log)?;
        for pending in symlinks {
            if let Some(parent) = pending.dest.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| format!("create {}: {error}", parent.display()))?;
            }
            if std::fs::symlink_metadata(&pending.dest).is_ok() {
                std::fs::remove_file(&pending.dest)
                    .map_err(|error| format!("remove {}: {error}", pending.dest.display()))?;
            }
            let target = std::fs::read_link(&pending.source)
                .map_err(|error| format!("readlink {}: {error}", pending.source.display()))?;
            log.info(format_args!("installing symlink {}", pending.dest.display()));
            symlink(&target, &pending.dest).map_err(|error| {
                format!("create symlink {}: {error}", pending.dest.display())
            })?;
        }
        apply_files(binary_files, log)?;
        Ok(())
    }
}

fn apply_files(files: Vec<Pending>, log: &Logger) -> Result<(), String> {
    for pending in files {
        if let Some(parent) = pending.dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("create {}: {error}", parent.display()))?;
        }
        if pending.binary_overwrite {
            log.warn(format_args!(
                "overwriting binary file without merge review: {}",
                pending.dest.display()
            ));
        } else {
            log.info(format_args!("installing {}", pending.dest.display()));
        }
        let existed = std::fs::symlink_metadata(&pending.dest).is_ok();
        if existed {
            std::fs::remove_file(&pending.dest)
                .map_err(|error| format!("remove {}: {error}", pending.dest.display()))?;
        }
        std::fs::copy(&pending.source, &pending.dest).map_err(|error| {
            format!(
                "copy {} to {}: {error}",
                pending.source.display(),
                pending.dest.display()
            )
        })?;
        if let Some(mode) = pending.mode {
            let permissions = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(&pending.dest, permissions).map_err(|error| {
                format!("chmod {}: {error}", pending.dest.display())
            })?;
        }
    }
    Ok(())
}

fn collect_entries(root: &Path, current: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let read_dir = std::fs::read_dir(current)
        .map_err(|error| format!("read dir {}: {error}", current.display()))?;
    for entry in read_dir {
        let entry = entry.map_err(|error| format!("read dir {}: {error}", current.display()))?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|error| format!("stat {}: {error}", path.display()))?;
        if meta.file_type().is_dir() {
            collect_entries(root, &path, out)?;
        } else {
            let rel = path
                .strip_prefix(root)
                .map_err(|_| format!("strip prefix for {}", path.display()))?
                .to_path_buf();
            out.push(rel);
        }
    }
    Ok(())
}

fn validate_symlink_target(root: &Path, link_dest: &Path, target: &Path) -> Result<(), String> {
    if target.is_absolute() {
        return Err(format!(
            "symlink {} points to absolute target {}",
            link_dest.display(),
            target.display()
        ));
    }
    let parent = link_dest
        .parent()
        .ok_or_else(|| format!("symlink {} has no parent", link_dest.display()))?;
    let joined = normalize_lexically(&parent.join(target));
    let root_norm = normalize_lexically(root);
    if !joined.starts_with(&root_norm) {
        return Err(format!(
            "symlink {} escapes plugin root: {}",
            link_dest.display(),
            target.display()
        ));
    }
    Ok(())
}

fn normalize_lexically(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}


#[cfg(test)]
mod tests {
    use super::*;

    fn write_file(path: &Path, contents: &[u8], mode: u32) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, contents).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn stages_and_applies_files_and_symlinks() {
        let source = TempDir::new().unwrap();
        let dest = TempDir::new().unwrap();
        write_file(&source.path().join("dir/tool.sh"), b"#!/bin/sh\necho hi\n", 0o755);
        symlink("dir/tool.sh", source.path().join("link")).unwrap();

        let logger = Logger::new();
        let mut stager = Stager::new().unwrap();
        stager
            .stage_tree(source.path(), dest.path(), &logger, "test")
            .unwrap();
        assert!(!dest.path().join("dir/tool.sh").exists());
        stager.apply(&logger).unwrap();

        let target = dest.path().join("dir/tool.sh");
        assert_eq!(std::fs::read(&target).unwrap(), b"#!/bin/sh\necho hi\n");
        assert_eq!(
            std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o755
        );
        let link = dest.path().join("link");
        assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("dir/tool.sh"));

        let mut stager = Stager::new().unwrap();
        stager
            .stage_tree(source.path(), dest.path(), &logger, "test")
            .unwrap();
        assert!(!stager.has_text_conflicts());
        stager.apply(&logger).unwrap();
    }

    #[test]
    fn rejects_symlinks_that_escape_destination_root() {
        let source = TempDir::new().unwrap();
        let dest = TempDir::new().unwrap();
        symlink("../outside", source.path().join("bad")).unwrap();
        let logger = Logger::new();
        let mut stager = Stager::new().unwrap();
        let error = stager
            .stage_tree(source.path(), dest.path(), &logger, "test")
            .unwrap_err();
        assert!(error.contains("escapes plugin root"), "{error}");
    }

    #[test]
    fn detects_text_conflicts_and_leaves_destination_untouched() {
        let source = TempDir::new().unwrap();
        let dest = TempDir::new().unwrap();
        write_file(&source.path().join("config.txt"), b"new text\n", 0o644);
        write_file(&dest.path().join("config.txt"), b"old text\n", 0o644);

        let logger = Logger::new();
        let mut stager = Stager::new().unwrap();
        stager
            .stage_tree(source.path(), dest.path(), &logger, "test")
            .unwrap();
        assert!(stager.has_text_conflicts());
        stager.apply(&logger).unwrap();
        assert_eq!(
            std::fs::read_to_string(dest.path().join("config.txt")).unwrap(),
            "old text\n"
        );
    }

    #[test]
    fn binary_overwrites_are_deferred_and_applied() {
        let source = TempDir::new().unwrap();
        let dest = TempDir::new().unwrap();
        write_file(&source.path().join("blob"), b"\0new\x01", 0o644);
        write_file(&dest.path().join("blob"), b"\0old\x01", 0o644);

        let logger = Logger::new();
        let mut stager = Stager::new().unwrap();
        stager
            .stage_tree(source.path(), dest.path(), &logger, "test")
            .unwrap();
        assert!(!stager.has_text_conflicts());
        stager.apply(&logger).unwrap();
        assert_eq!(
            std::fs::read(dest.path().join("blob")).unwrap(),
            b"\0new\x01"
        );
    }
}
