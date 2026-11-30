use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub user_id: String,
    pub display_name: String,
    pub excel_path: String,
    pub custom_sync_dir: String,
    pub auto_detect_excel: bool,
    pub auto_open_excel: bool,
    pub sound_enabled: bool,
    pub toast_enabled: bool,
    pub theme: String,
    pub pinned: bool,
    pub long_session_alert_mins: u32,
}

impl Default for AppConfig {
    fn default() -> Self {
        let os_user = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "Kullanıcı".to_string());

        Self {
            user_id: Uuid::new_v4().to_string(),
            display_name: capitalize_first(&os_user),
            excel_path: String::new(),
            custom_sync_dir: String::new(),
            auto_detect_excel: true,
            auto_open_excel: true,
            sound_enabled: true,
            toast_enabled: true,
            theme: "dark".to_string(),
            pinned: false,
            long_session_alert_mins: 45,
        }
    }
}

fn capitalize_first(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return "Kullanıcı".to_string();
    }
    let mut chars = trimmed.chars();
    match chars.next() {
        None => "Kullanıcı".to_string(),
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

impl AppConfig {
    pub fn is_configured(&self) -> bool {
        !self.display_name.trim().is_empty() && !self.excel_path.trim().is_empty()
    }

    pub fn excel_filename(&self) -> String {
        Path::new(self.excel_path.trim())
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Dosya seçilmedi".to_string())
    }

    pub fn resolve_sync_dir(&self) -> Option<PathBuf> {
        let custom = self.custom_sync_dir.trim();
        if !custom.is_empty() {
            return Some(PathBuf::from(custom));
        }
        let excel = self.excel_path.trim();
        if excel.is_empty() {
            return None;
        }
        Path::new(excel)
            .parent()
            .map(|p| p.join(".log-assistant"))
    }

    pub fn load_from(path: &Path) -> Self {
        if let Ok(content) = fs::read_to_string(path) {
            if let Ok(mut cfg) = serde_json::from_str::<AppConfig>(&content) {
                if cfg.user_id.trim().is_empty() {
                    cfg.user_id = Uuid::new_v4().to_string();
                }
                if cfg.display_name.trim().is_empty() {
                    cfg.display_name = AppConfig::default().display_name;
                }
                return cfg;
            }
        }
        if path.exists() {
            // Keep the unreadable file so a corrupt config is never silently lost.
            let _ = fs::copy(path, path.with_extension("json.corrupt.bak"));
        }
        let cfg = Self::default();
        let _ = cfg.save_to(path);
        cfg
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Ayar klasörü oluşturulamadı: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Ayar serileştirilemedi: {e}"))?;
        let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
        fs::write(&tmp, json).map_err(|e| format!("Ayar yazılamadı: {e}"))?;
        fs::rename(&tmp, path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("Ayar kaydedilemedi: {e}")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_default_sidecar_dir() {
        let cfg = AppConfig {
            excel_path: "/tmp/shared/Gunluk_LOG.xlsx".to_string(),
            ..Default::default()
        };
        assert_eq!(
            cfg.resolve_sync_dir(),
            Some(PathBuf::from("/tmp/shared/.log-assistant"))
        );
        assert_eq!(cfg.excel_filename(), "Gunluk_LOG.xlsx");
    }

    #[test]
    fn corrupt_config_is_backed_up_before_reset() {
        let dir = std::env::temp_dir().join(format!("log_cfg_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        fs::write(&path, "{ not json").unwrap();

        let cfg = AppConfig::load_from(&path);

        let backup = dir.join("config.json.corrupt.bak");
        assert_eq!(fs::read_to_string(&backup).unwrap(), "{ not json");
        assert!(cfg.excel_path.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn custom_sync_dir_overrides_default() {
        let cfg = AppConfig {
            excel_path: "/tmp/shared/Gunluk_LOG.xlsx".to_string(),
            custom_sync_dir: "/tmp/custom-sync".to_string(),
            ..Default::default()
        };
        assert_eq!(
            cfg.resolve_sync_dir(),
            Some(PathBuf::from("/tmp/custom-sync"))
        );
    }
}
