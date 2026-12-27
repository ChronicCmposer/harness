pub mod cli;
pub mod config;
pub mod editor;
pub mod input;
pub mod keys;
pub mod signal;

mod build_info {
    include!(env!("BUILD_INFO_RS"));
}

pub use build_info::{COMMIT, VERSION};
pub use cli::USAGE;
