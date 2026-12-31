//! Privacy-respecting, minisign-verified in-app updater powered by `atlify-updater` (RFC-0003).

use std::path::PathBuf;

use atlify_updater::AppUpdateConfig;
use gpui_kit::{Context, Entity};

pub use atlify_updater::{
    Updater, can_self_update, progress_percent, requires_manual_download, should_auto_check,
    status_summary,
};

/// Fallback Releases page for manual / package-manager-owned installs.
pub const RELEASES_URL: &str = "https://releases.atlify.com/skriv";

/// Hardcoded minisign public key embedded in Skriv builds; private key lives only in release CI.
pub const MINISIGN_PUBLIC_KEY: &str = "RWQq1wtFvpMjR//KjLcx9GOl4A7J2WI6kyLFrQdu9YA1H0Y4x+iCLfpE";

pub const APP_ID: &str = "com.atlify.skriv";

pub const META_AUTO_UPDATE_CHECK: &str = "auto_update_check";
pub const META_LAST_UPDATE_CHECK_MS: &str = "last_update_check_ms";

/// Construct the GPUI `Entity<Updater>` backed by Skriv's signed static manifest.
pub fn build_updater<T: 'static>(data_dir: PathBuf, cx: &mut Context<T>) -> Entity<Updater> {
    let cfg = AppUpdateConfig::for_atlify_app(
        "skriv",
        APP_ID,
        env!("CARGO_PKG_VERSION"),
        MINISIGN_PUBLIC_KEY,
    );
    atlify_updater::build_updater(&cfg, data_dir, cx)
}
