use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Base URL of the Game List server (no trailing slash needed).
    pub server_url: String,
    /// Scoped API key created in Game List Account settings (`glk_...`).
    /// Leave blank when connecting to a local demo server (`ACCOUNT_MODE=0`).
    pub api_key: String,
    /// False (default) = Match ROCKNIX / H700 Gamepad physical A=Confirm, B=Back.
    /// True = Swap A and B buttons (B=Confirm, A=Back).
    pub swap_ab: bool,
    /// Larger, higher-contrast text & spacious 3-column grid tuned for 3.5" 640x480 screens (RG35XXSP).
    pub large_text: bool,
    /// Enable built-in offline retro showcase library (great for trying the UI without Wi-Fi).
    pub demo_mode: bool,
    /// Start collection screens in Cover Art Grid mode (true) or Split List mode (false).
    pub grid_view: bool,
    /// Desktop window scale factor (ignored on ROCKNIX fullscreen).
    pub window_scale: u32,
    /// Optional explicit directory for cover art & library cache.
    pub cache_dir: Option<String>,
    /// Optional list ID to automatically import discovered device ROMs into on sync/rescan.
    pub auto_import_list_id: String,
    /// Check GitHub Releases in the background on startup and notify when an update is available.
    pub auto_check_updates: bool,
    /// Automatically download, SHA-256 verify, and install updates on boot on ROCKNIX.
    pub auto_install_updates: bool,
    /// Release tag the user chose to skip dismissing from automatic startup popups.
    pub dismissed_update_tag: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            server_url: "https://gamelist.thoughtbubble.dev".to_string(),
            api_key: String::new(),
            swap_ab: false,
            large_text: true,
            demo_mode: false,
            grid_view: true,
            window_scale: 2,
            cache_dir: None,
            auto_import_list_id: String::new(),
            auto_check_updates: true,
            auto_install_updates: false,
            dismissed_update_tag: String::new(),
        }
    }
}

impl AppConfig {
    pub fn normalized_server_url(&self) -> String {
        self.server_url.trim().trim_end_matches('/').to_string()
    }

    pub fn has_api_key(&self) -> bool {
        !self.api_key.trim().is_empty()
    }

    pub fn masked_api_key(&self) -> String {
        let k = self.api_key.trim();
        if k.is_empty() {
            return "(not set)".to_string();
        }
        if k.len() <= 10 {
            return "••••••••".to_string();
        }
        format!("{}••••{}", &k[..6], &k[k.len() - 4..])
    }

    pub fn config_path() -> PathBuf {
        if let Ok(explicit) = std::env::var("GAMELIST_CONFIG") {
            return PathBuf::from(explicit);
        }
        if let Ok(cwd) = std::env::current_dir() {
            let local = cwd.join("config.toml");
            if local.exists() || cwd.join("config.example.toml").exists() {
                return local;
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let beside = dir.join("config.toml");
                if beside.exists() || dir.join("config.example.toml").exists() {
                    return beside;
                }
            }
        }
        if let Some(cfg_dir) = dirs::config_dir() {
            return cfg_dir.join("gamelist-rocknix").join("config.toml");
        }
        PathBuf::from("config.toml")
    }

    pub fn resolve_cache_dir(&self) -> PathBuf {
        if let Some(custom) = &self.cache_dir {
            if !custom.trim().is_empty() {
                return PathBuf::from(custom);
            }
        }
        if let Ok(env_dir) = std::env::var("GAMELIST_CACHE_DIR") {
            return PathBuf::from(env_dir);
        }
        if let Ok(cwd) = std::env::current_dir() {
            if cwd.join("config.toml").exists() || cwd.join("config.example.toml").exists() {
                return cwd.join("cache");
            }
        }
        if let Some(cache) = dirs::cache_dir() {
            return cache.join("gamelist-rocknix");
        }
        PathBuf::from("cache")
    }

    pub fn load() -> (Self, PathBuf) {
        let path = Self::config_path();
        if path.exists() {
            if let Ok(text) = fs::read_to_string(&path) {
                if let Ok(mut cfg) = toml::from_str::<AppConfig>(&text) {
                    if cfg.server_url.trim().is_empty() {
                        cfg.server_url = AppConfig::default().server_url;
                    }
                    return (cfg, path);
                }
            }
        }
        let mut cfg = Self::default();
        if let Ok(url) = std::env::var("GAMELIST_URL") {
            if !url.trim().is_empty() {
                cfg.server_url = url;
            }
        }
        if let Ok(key) = std::env::var("GAMELIST_API_KEY") {
            if !key.trim().is_empty() {
                cfg.api_key = key;
            }
        }
        (cfg, path)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("creating config dir {}", parent.display()))?;
            }
        }
        let body = toml::to_string_pretty(self).context("serializing config.toml")?;
        fs::write(path, body).with_context(|| format!("writing {}", path.display()))?;
        Ok(())
    }
}
