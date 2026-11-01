use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

pub const EXAMPLE: &str = r#"# Bambu Monitor configuration.
#
# Each printer needs LAN access: its IP address, serial number, and the
# 8-character access code from the printer's screen (Settings > Network).
# Controls (pause/stop/light) need Developer Mode on recent firmware.

# Optional: path to ffmpeg, used for RTSPS cameras (X1, H2D, P2S).
# Defaults to $BAMBU_MONITOR_FFMPEG, then `ffmpeg` on PATH.
# ffmpeg = "/opt/homebrew/bin/ffmpeg"

# [[printer]]
# name = "P1S"
# model = "p1s"            # p1s, p1p, a1, a1mini, x1c, h2d, ...
# host = "192.168.1.50"
# serial = "01P00A000000000"
# access_code = "12345678"
"#;

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Config {
    pub ffmpeg: Option<String>,
    #[serde(default, rename = "printer")]
    pub printers: Vec<PrinterConfig>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PrinterConfig {
    pub name: String,
    pub model: String,
    pub host: String,
    pub serial: String,
    pub access_code: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraKind {
    /// P1 and A1 series: TLS socket on port 6000 streaming JPEG frames.
    Jpeg,
    /// X1, H2 and P2 series: RTSPS on port 322.
    Rtsps,
}

impl PrinterConfig {
    pub fn camera_kind(&self) -> CameraKind {
        let model = self.model.to_ascii_lowercase().replace([' ', '-', '_'], "");
        if model.starts_with("p1") || model.starts_with("a1") {
            CameraKind::Jpeg
        } else {
            CameraKind::Rtsps
        }
    }
}

impl Config {
    pub fn ffmpeg_path(&self) -> String {
        self.ffmpeg
            .clone()
            .or_else(|| std::env::var("BAMBU_MONITOR_FFMPEG").ok())
            .unwrap_or_else(|| "ffmpeg".into())
    }
}

/// Loads the config, writing a commented example when none exists yet.
pub fn load(path: &Path) -> Result<Config> {
    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, EXAMPLE)?;
        restrict_permissions(path);
    }
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}

pub fn default_path(config_dir: PathBuf) -> PathBuf {
    config_dir.join("config.toml")
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict_permissions(_: &Path) {}
