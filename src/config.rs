use std::fs;
use std::path::PathBuf;

use crate::i18n::Language;

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub language: Language,
    pub enabled: bool,
    pub volume_step: u8,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            language: Language::detect_system(),
            enabled: true,
            volume_step: 4,
        }
    }
}

impl AppConfig {
    fn config_path() -> Option<PathBuf> {
        let appdata = std::env::var_os("APPDATA")?;
        let mut path = PathBuf::from(appdata);
        path.push("TaskbarVolumeManager");
        path.push("config.ini");
        Some(path)
    }

    pub fn load() -> Self {
        let mut cfg = Self::default();
        let Some(path) = Self::config_path() else {
            return cfg;
        };
        let Ok(contents) = fs::read_to_string(path) else {
            return cfg;
        };

        for line in contents.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((key, value)) = line.split_once('=') {
                match key.trim() {
                    "language" => {
                        if let Some(lang) = Language::from_code(value) {
                            cfg.language = lang;
                        }
                    }
                    "enabled" => {
                        if let Ok(v) = value.trim().parse::<bool>() {
                            cfg.enabled = v;
                        }
                    }
                    "volume_step" => {
                        if let Ok(v) = value.trim().parse::<u8>() {
                            cfg.volume_step = v.clamp(1, 20);
                        }
                    }
                    _ => {}
                }
            }
        }
        cfg
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let body = format!(
            "language={}\nenabled={}\nvolume_step={}\n",
            self.language.as_code(),
            self.enabled,
            self.volume_step
        );
        let _ = fs::write(path, body);
    }
}
