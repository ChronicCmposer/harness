use std::fmt;

use serde_json::{Map, Value, json};

use crate::tools::{Tool, empty_parameters, require_object};
use crate::types::ToolResult;

mod libharness_build_info {
    include!(env!("LIBHARNESS_BUILD_INFO_RS"));
}

pub const BUILD_INFO_TOOL_NAME: &str = "build_info";
pub const BUILD_INFO_TOOL_DESCRIPTION: &str =
    "Return build and configuration information for this harness.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildInfoError {
    message: String,
}

impl BuildInfoError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for BuildInfoError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for BuildInfoError {}

#[derive(Debug, Clone, PartialEq)]
pub struct BuildInfo {
    version: String,
    commit: String,
    config_path: Option<String>,
    extras: Map<String, Value>,
}

impl BuildInfo {
    pub fn parse_json(input: &str) -> Result<Self, BuildInfoError> {
        let value: Value = serde_json::from_str(input)
            .map_err(|_| BuildInfoError::new("invalid build info: malformed JSON"))?;
        let object = value.as_object().ok_or_else(|| {
            BuildInfoError::new("invalid build info: top-level value must be a JSON object")
        })?;
        let version = required_non_empty_string(object, "version")?;
        let commit = required_non_empty_string(object, "commit")?;
        let mut extras = Map::new();
        for (key, value) in object {
            if key == "version" || key == "commit" {
                continue;
            }
            if key == "configPath" || key == "libharness" {
                return Err(BuildInfoError::new(
                    "invalid build info: extra key is reserved",
                ));
            }
            extras.insert(key.clone(), value.clone());
        }
        Ok(Self {
            version,
            commit,
            config_path: None,
            extras,
        })
    }

    pub fn with_config_path(mut self, config_path: impl Into<String>) -> Self {
        let path = config_path.into();
        self.config_path = (!path.is_empty()).then_some(path);
        self
    }
}

fn required_non_empty_string(
    object: &Map<String, Value>,
    field: &str,
) -> Result<String, BuildInfoError> {
    let message = format!("invalid build info: {field} must be a non-empty string");
    let Some(value) = object.get(field) else {
        return Err(BuildInfoError::new(message));
    };
    let Some(text) = value.as_str() else {
        return Err(BuildInfoError::new(message));
    };
    if text.is_empty() {
        return Err(BuildInfoError::new(message));
    }
    Ok(text.to_owned())
}

pub fn libharness_build_info() -> Value {
    json!({
        "version": libharness_build_info::VERSION,
        "commit": libharness_build_info::COMMIT,
    })
}

pub struct BuildInfoTool {
    build_info: Option<BuildInfo>,
    config_path: Option<String>,
}

impl BuildInfoTool {
    pub fn new(build_info: Option<BuildInfo>) -> Self {
        Self {
            build_info,
            config_path: None,
        }
    }

    pub fn from_json(input: &str) -> Result<Self, BuildInfoError> {
        Ok(Self {
            build_info: Some(BuildInfo::parse_json(input)?),
            config_path: None,
        })
    }

    pub fn with_config_path(mut self, config_path: impl Into<String>) -> Self {
        let path = config_path.into();
        self.config_path = (!path.is_empty()).then_some(path);
        self
    }

    fn output(&self) -> Value {
        let mut output = Map::new();
        if let Some(info) = &self.build_info {
            output.insert("version".to_owned(), Value::String(info.version.clone()));
            output.insert("commit".to_owned(), Value::String(info.commit.clone()));
        }
        let config_path = self
            .config_path
            .as_deref()
            .or_else(|| self.build_info.as_ref().and_then(|info| info.config_path.as_deref()));
        if let Some(config_path) = config_path {
            output.insert(
                "configPath".to_owned(),
                Value::String(config_path.to_owned()),
            );
        }
        output.insert("libharness".to_owned(), libharness_build_info());
        if let Some(info) = &self.build_info {
            for (key, value) in &info.extras {
                output.insert(key.clone(), value.clone());
            }
        }
        Value::Object(output)
    }
}

impl Tool for BuildInfoTool {
    fn name(&self) -> &str {
        BUILD_INFO_TOOL_NAME
    }

    fn description(&self) -> &str {
        BUILD_INFO_TOOL_DESCRIPTION
    }

    fn parameters(&self) -> Value {
        empty_parameters()
    }

    fn execute(&self, arguments: &Value) -> ToolResult {
        if let Err(result) = require_object(self.name(), arguments) {
            return result;
        }
        ToolResult::success(self.output().to_string())
    }

    fn parallel_safe(&self) -> bool {
        true
    }
}
