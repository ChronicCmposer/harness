use deploy_api::{register_check, DeployContext, Logger};

pub fn check_brave_api_key(_context: &DeployContext, _logger: &Logger) -> Result<(), String> {
    match std::env::var("BRAVE_API_KEY") {
        Ok(value) if !value.is_empty() => Ok(()),
        _ => Err("BRAVE_API_KEY is not set".to_string()),
    }
}

register_check!("brave-search", check_brave_api_key);
