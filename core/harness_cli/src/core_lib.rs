pub mod cli;
pub mod config;
pub mod editor;
pub mod input;
pub mod keys;
pub mod render;
pub mod signal;
pub mod stats;
pub mod theme;

mod build_info {
    include!(env!("BUILD_INFO_RS"));
}

pub use build_info::{COMMIT, VERSION};
pub use cli::USAGE;
