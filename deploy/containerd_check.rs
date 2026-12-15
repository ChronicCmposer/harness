use deploy_api::{register_check, DeployContext, Logger};

pub const REQUIRED_CONTAINERD: (u64, u64, u64) = (2, 1, 9);
pub const REQUIRED_CONTAINERD_TEXT: &str = "2.1.9";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl Version {
    pub fn parse(token: &str) -> Option<Self> {
        let token = token.trim();
        let token = token.strip_prefix('v').unwrap_or(token);
        let token = token
            .split_once(|character| character == '-' || character == '+')
            .map(|(core, _)| core)
            .unwrap_or(token);
        let mut parts = token.split('.');
        let major = parts.next()?.parse::<u64>().ok()?;
        let minor = parts.next()?.parse::<u64>().ok()?;
        let patch = parts.next()?.parse::<u64>().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

pub fn parse_version(output: &str) -> Result<Version, String> {
    for token in output.split_whitespace() {
        if let Some(version) = Version::parse(token) {
            return Ok(version);
        }
    }
    Err(format!(
        "could not parse containerd version from output {:?}",
        output.trim()
    ))
}

fn version_required() -> Version {
    Version {
        major: REQUIRED_CONTAINERD.0,
        minor: REQUIRED_CONTAINERD.1,
        patch: REQUIRED_CONTAINERD.2,
    }
}

fn command_output(program: &str, arg: &str) -> Result<String, String> {
    let output = std::process::Command::new(program)
        .arg(arg)
        .output()
        .map_err(|error| format!("run {program} {arg}: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "{program} {arg} failed with status {}: {}",
            output.status,
            stderr.trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn check_containerd(_context: &DeployContext, _logger: &Logger) -> Result<(), String> {
    let output = command_output("containerd", "--version")
        .map_err(|error| format!("containerd is not available: {error}"))?;
    let detected = parse_version(&output)
        .map_err(|error| format!("{error}; required containerd >= {REQUIRED_CONTAINERD_TEXT}"))?;
    let required = version_required();
    if detected < required {
        return Err(format!(
            "detected containerd version {detected}, required >= {REQUIRED_CONTAINERD_TEXT}"
        ));
    }

    let ctr_output = command_output("ctr", "--version")
        .map_err(|error| format!("ctr CLI is not available or failed: {error}"))?;
    if ctr_output.trim().is_empty() {
        return Err("ctr --version produced no output".to_string());
    }
    Ok(())
}

register_check!("containerd", check_containerd);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_containerd_versions() {
        assert_eq!(
            parse_version("containerd github.com/containerd/containerd/v2 v2.1.9 abcdef").unwrap(),
            Version { major: 2, minor: 1, patch: 9 }
        );
        assert_eq!(
            parse_version("containerd containerd.io 2.2.0\n").unwrap(),
            Version { major: 2, minor: 2, patch: 0 }
        );
        assert_eq!(
            parse_version("containerd v2.1.9-rc.1").unwrap(),
            Version { major: 2, minor: 1, patch: 9 }
        );
        assert_eq!(
            parse_version("v3.0.0+meta").unwrap(),
            Version { major: 3, minor: 0, patch: 0 }
        );
    }

    #[test]
    fn rejects_unparseable_version_output() {
        assert!(parse_version("containerd unknown").is_err());
        assert!(parse_version("").is_err());
        assert!(Version::parse("2.1").is_none());
        assert!(Version::parse("2.1.9.4").is_none());
    }

    #[test]
    fn enforces_minimum_version() {
        let required = version_required();
        assert!(Version::parse("2.1.9").unwrap() >= required);
        assert!(Version::parse("2.10.0").unwrap() >= required);
        assert!(Version::parse("3.0.0").unwrap() >= required);
        assert!(Version::parse("2.1.8").unwrap() < required);
        assert!(Version::parse("1.9.9").unwrap() < required);
    }
}
