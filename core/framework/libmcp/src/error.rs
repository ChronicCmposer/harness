use std::os::raw::c_int;

pub const STATUS_OK: c_int = 0;
pub const STATUS_INVALID_ARGUMENT: c_int = 1;
pub const STATUS_CONFIG: c_int = 2;
pub const STATUS_RUNTIME: c_int = 3;
pub const STATUS_PANIC: c_int = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: c_int,
    pub message: String,
}

impl ApiError {
    pub fn invalid_argument(message: impl Into<String>) -> Self {
        Self {
            status: STATUS_INVALID_ARGUMENT,
            message: message.into(),
        }
    }

    pub fn config(message: impl Into<String>) -> Self {
        Self {
            status: STATUS_CONFIG,
            message: message.into(),
        }
    }

    pub fn runtime(message: impl Into<String>) -> Self {
        Self {
            status: STATUS_RUNTIME,
            message: message.into(),
        }
    }

    pub fn panic(message: impl Into<String>) -> Self {
        Self {
            status: STATUS_PANIC,
            message: message.into(),
        }
    }
}
