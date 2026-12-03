//! This build's version and commit, as the logs, crash reports and the remote control give them.

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The version shown: [`VERSION`], or on Android the package's own `versionName`, which a build
/// ahead of the workspace's version names (`0.6.0-pre`, android/RELEASING.md).
#[cfg(target_os = "android")]
pub fn shown_version() -> &'static str {
    crate::android::version()
}

/// The version shown: [`VERSION`] (Android's is the package's own).
#[cfg(not(target_os = "android"))]
pub fn shown_version() -> &'static str {
    VERSION
}

pub const COMMIT: &str = env!("MDM_COMMIT");

/// The repository crash reports are filed in.
pub const REPO: &str = "https://github.com/anefzaoui/misterdownloadmanager";
