#[path = "logging.rs"]
pub mod logging;

pub use logging::{init_logging, LogLevel, Logger};

use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct DeployContext {
    deployment_root: PathBuf,
    plugin_dir: PathBuf,
    config_dir: PathBuf,
    data_dir: PathBuf,
}

impl DeployContext {
    pub fn new(
        deployment_root: PathBuf,
        plugin_dir: PathBuf,
        config_dir: PathBuf,
        data_dir: PathBuf,
    ) -> Self {
        Self {
            deployment_root,
            plugin_dir,
            config_dir,
            data_dir,
        }
    }

    pub fn deployment_root(&self) -> &Path {
        &self.deployment_root
    }

    pub fn plugin_dir(&self) -> &Path {
        &self.plugin_dir
    }

    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }
}

#[repr(C)]
pub struct DeployCheck {
    pub id: &'static str,
    pub run: fn(&DeployContext, &Logger) -> Result<(), String>,
}

#[macro_export]
macro_rules! register_check {
    ($id:expr, $function:path) => {
        #[used]
        #[unsafe(link_section = "harness_deploy_checks")]
        static _DEPLOY_CHECK: $crate::DeployCheck = $crate::DeployCheck {
            id: $id,
            run: $function,
        };

        #[inline(never)]
        pub fn __harness_deploy_check_anchor() -> *const () {
            (&raw const _DEPLOY_CHECK).cast()
        }
    };
}

#[macro_export]
macro_rules! log_trace {
    ($logger:expr, $($arg:tt)*) => {
        $logger.trace(format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_debug {
    ($logger:expr, $($arg:tt)*) => {
        $logger.debug(format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_info {
    ($logger:expr, $($arg:tt)*) => {
        $logger.info(format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_warn {
    ($logger:expr, $($arg:tt)*) => {
        $logger.warn(format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! log_error {
    ($logger:expr, $($arg:tt)*) => {
        $logger.error(format_args!($($arg)*))
    };
}

pub fn registered_checks() -> Vec<&'static DeployCheck> {
    let mut checks = Vec::new();
    unsafe {
        let mut current = &raw const __start_harness_deploy_checks;
        let end = &raw const __stop_harness_deploy_checks;
        while current < end {
            checks.push(&*current);
            current = current.add(1);
        }
    }
    checks.sort_by_key(|check| check.id);
    checks
}

#[allow(improper_ctypes)]
unsafe extern "C" {
    static __start_harness_deploy_checks: DeployCheck;
    static __stop_harness_deploy_checks: DeployCheck;
}
