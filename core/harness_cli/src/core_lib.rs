pub mod cli;
pub mod config;

mod build_info {
    include!(env!("BUILD_INFO_RS"));
}

pub use build_info::{COMMIT, VERSION};
pub use cli::USAGE;
