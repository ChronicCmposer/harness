use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct MergeTool {
    program: PathBuf,
    args: Vec<String>,
    uses_merged: bool,
}

fn tokenize(command: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut token_started = false;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in command.chars() {
        if escaped {
            current.push(ch);
            token_started = true;
            escaped = false;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escaped = true;
            token_started = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                current.push(ch);
            }
            token_started = true;
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                token_started = true;
            }
            c if c.is_whitespace() => {
                if token_started {
                    tokens.push(std::mem::take(&mut current));
                    token_started = false;
                }
            }
            c => {
                current.push(c);
                token_started = true;
            }
        }
    }
    if escaped {
        return Err("merge tool command ends with a dangling escape".to_string());
    }
    if quote.is_some() {
        return Err("merge tool command has an unterminated quote".to_string());
    }
    if token_started {
        tokens.push(current);
    }
    if tokens.is_empty() {
        return Err("merge tool command is empty".to_string());
    }
    Ok(tokens)
}

fn validate_placeholders(template: &str) -> Result<bool, String> {
    let mut seen_old = false;
    let mut seen_new = false;
    let mut seen_merged = false;
    let mut chars = template.char_indices().peekable();
    while let Some((_, ch)) = chars.next() {
        match ch {
            '{' => {
                let start = chars.peek().map(|(index, _)| *index).unwrap_or(template.len());
                let mut end = None;
                let mut name = String::new();
                for (index, next) in chars.by_ref() {
                    if next == '}' {
                        end = Some(index);
                        break;
                    }
                    if next == '{' {
                        return Err(format!(
                            "merge tool command has nested '{{' at byte {start}"
                        ));
                    }
                    name.push(next);
                }
                let Some(end) = end else {
                    return Err(format!(
                        "merge tool command has an unterminated placeholder at byte {start}"
                    ));
                };
                let _ = end;
                match name.as_str() {
                    "old" => seen_old = true,
                    "new" => seen_new = true,
                    "merged" => seen_merged = true,
                    other => {
                        return Err(format!(
                            "merge tool command has unknown placeholder {{{other}}}; {}",
                            instructions()
                        ));
                    }
                }
            }
            '}' => {
                return Err(format!(
                    "merge tool command has an unmatched '}}'; {}",
                    instructions()
                ));
            }
            _ => {}
        }
    }
    for (seen, placeholder) in [(seen_old, "{old}"), (seen_new, "{new}")] {
        if !seen {
            return Err(format!(
                "merge tool command must contain {placeholder} placeholder; {}",
                instructions()
            ));
        }
    }
    Ok(seen_merged)
}

fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && (meta.permissions().mode() & 0o111) != 0)
        .unwrap_or(false)
}

fn resolve_program(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        let path = PathBuf::from(program);
        return is_executable(&path).then_some(path);
    }
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(program);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

pub fn instructions() -> String {
    "configure a merge tool with --merge-tool '<command using {old} {new} [{merged}]>' or DEPLOY_MERGE_TOOL; by default deploy probes nvim then vim and runs '<tool> -d {old} {merged} {new}'"
        .to_string()
}

pub fn resolve_merge_tool(configured: Option<&str>) -> Result<MergeTool, String> {
    let template = match configured {
        Some(value) if !value.trim().is_empty() => value.trim().to_string(),
        _ => {
            let program = resolve_program("nvim")
                .or_else(|| resolve_program("vim"))
                .ok_or_else(|| format!("neither nvim nor vim was found on PATH; {}", instructions()))?;
            format!("'{}' -d {{old}} {{merged}} {{new}}", program.display())
        }
    };
    let uses_merged = validate_placeholders(&template)?;
    let tokens = tokenize(&template)?;
    let program_token = &tokens[0];
    if program_token.contains('{') || program_token.contains('}') {
        return Err(format!(
            "merge tool program token must not contain placeholders: {program_token}"
        ));
    }
    let program = resolve_program(program_token).ok_or_else(|| {
        format!(
            "merge tool program {program_token:?} was not found or is not executable; {}",
            instructions()
        )
    })?;
    Ok(MergeTool {
        program,
        args: tokens[1..].to_vec(),
        uses_merged,
    })
}

fn expand_arg(template: &str, old: &Path, new: &Path, merged: &Path) -> String {
    template
        .replace("{old}", &old.to_string_lossy())
        .replace("{new}", &new.to_string_lossy())
        .replace("{merged}", &merged.to_string_lossy())
}

impl MergeTool {
    pub fn uses_merged(&self) -> bool {
        self.uses_merged
    }
}

pub fn run_merge_tool(
    tool: &MergeTool,
    old: &Path,
    new: &Path,
    merged: &Path,
) -> Result<(), String> {
    let args: Vec<String> = tool
        .args
        .iter()
        .map(|arg| expand_arg(arg, old, new, merged))
        .collect();
    let status = std::process::Command::new(&tool.program)
        .args(&args)
        .status()
        .map_err(|error| format!("run merge tool {}: {error}", tool.program.display()))?;
    if !status.success() {
        return Err(format!("merge tool exited with status {status}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_program() -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "harness-merge-tool-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&path, b"").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn tokenizes_quotes_and_escapes() {
        assert_eq!(
            tokenize("tool -d \"a b\" 'c d' e\\ f \"\"").unwrap(),
            vec!["tool", "-d", "a b", "c d", "e f", ""]
        );
        assert!(tokenize("tool 'unterminated").is_err());
        assert!(tokenize("tool trailing\\").is_err());
        assert!(tokenize("   ").is_err());
    }

    #[test]
    fn validates_required_and_known_placeholders() {
        let program = temp_program();
        let command = format!(
            "'{}' -d {{old}} {{merged}} {{new}}",
            program.display()
        );
        let tool = resolve_merge_tool(Some(&command)).unwrap();
        assert_eq!(tool.program, program);
        assert_eq!(tool.args, vec!["-d", "{old}", "{merged}", "{new}"]);

        let two_pane = format!("'{}' {{old}} {{new}}", program.display());
        let two_pane_tool = resolve_merge_tool(Some(&two_pane)).unwrap();
        assert!(!two_pane_tool.uses_merged());
        assert_eq!(two_pane_tool.args, vec!["{old}", "{new}"]);

        let missing_new = format!("'{}' {{old}} {{merged}}", program.display());
        assert!(resolve_merge_tool(Some(&missing_new)).is_err());

        let unknown = format!(
            "'{}' {{old}} {{new}} {{merged}} {{other}}",
            program.display()
        );
        assert!(resolve_merge_tool(Some(&unknown)).is_err());

        let placeholder_program = "{old} {new} {merged}";
        assert!(resolve_merge_tool(Some(placeholder_program)).is_err());
        let _ = std::fs::remove_file(program);
    }

    #[test]
    fn expands_placeholders_per_argument() {
        let expanded = expand_arg(
            "--file={old}:{merged}:{new}",
            Path::new("/tmp/old"),
            Path::new("/tmp/new"),
            Path::new("/tmp/merged"),
        );
        assert_eq!(expanded, "--file=/tmp/old:/tmp/merged:/tmp/new");
    }
}
