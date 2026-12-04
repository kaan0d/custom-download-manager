//! This build's version and commit, as the logs and crash reports give them.

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const COMMIT: &str = env!("MDM_COMMIT");
