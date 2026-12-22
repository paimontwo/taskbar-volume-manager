use windows::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    Turkish,
}

impl Language {
    pub fn detect_system() -> Self {
        let lang_id = unsafe { GetUserDefaultUILanguage() };
        if (lang_id & 0x03FF) == 0x1F {
            Self::Turkish
        } else {
            Self::English
        }
    }

    pub fn as_code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Turkish => "tr",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        match code.trim().to_ascii_lowercase().as_str() {
            "en" => Some(Self::English),
            "tr" => Some(Self::Turkish),
            _ => None,
        }
    }
}

pub struct Strings {
    pub status_enabled: &'static str,
    pub status_disabled: &'static str,
    pub menu_enable: &'static str,
    pub menu_disable: &'static str,
    pub menu_startup: &'static str,
    pub menu_language: &'static str,
    pub menu_lang_en: &'static str,
    pub menu_lang_tr: &'static str,
    pub menu_step: &'static str,
    pub menu_check_updates: &'static str,
    pub menu_exit: &'static str,
    pub master_volume: &'static str,
    pub muted: &'static str,
    pub no_audio: &'static str,
    pub tooltip_enabled: &'static str,
    pub tooltip_disabled: &'static str,
    pub update_title: &'static str,
    pub update_up_to_date: &'static str,
    pub update_available: &'static str,
    pub update_error: &'static str,
    pub update_download_failed: &'static str,
    pub already_running: &'static str,
}

const EN: Strings = Strings {
    status_enabled: "Status: Active",
    status_disabled: "Status: Paused",
    menu_enable: "Enable",
    menu_disable: "Disable",
    menu_startup: "Start with Windows",
    menu_language: "Language",
    menu_lang_en: "English",
    menu_lang_tr: "Türkçe",
    menu_step: "Volume Step",
    menu_check_updates: "Check for Updates",
    menu_exit: "Exit",
    master_volume: "Master Volume",
    muted: "Muted",
    no_audio: "No audio",
    tooltip_enabled: "Taskbar Volume Manager (Active - Click to pause)",
    tooltip_disabled: "Taskbar Volume Manager (Paused - Click to resume)",
    update_title: "Taskbar Volume Manager",
    update_up_to_date: "You are already on the latest version (v{version}).",
    update_available: "Version v{latest} is available (current: v{current}).\nDownload and install now?",
    update_error: "Could not check for updates.",
    update_download_failed: "Failed to download or apply the update.",
    already_running: "Taskbar Volume Manager is already running in the system tray.",
};

const TR: Strings = Strings {
    status_enabled: "Durum: Etkin",
    status_disabled: "Durum: Devre Dışı",
    menu_enable: "Etkinleştir",
    menu_disable: "Devre Dışı Bırak",
    menu_startup: "Windows ile Başlat",
    menu_language: "Dil",
    menu_lang_en: "English",
    menu_lang_tr: "Türkçe",
    menu_step: "Ses Adımı",
    menu_check_updates: "Güncellemeleri Denetle",
    menu_exit: "Çıkış",
    master_volume: "Ana Ses",
    muted: "Sessiz",
    no_audio: "Ses yok",
    tooltip_enabled: "Taskbar Volume Manager (Etkin - Durdurmak için tıkla)",
    tooltip_disabled: "Taskbar Volume Manager (Devre Dışı - Başlatmak için tıkla)",
    update_title: "Taskbar Volume Manager",
    update_up_to_date: "Zaten en güncel sürümü kullanıyorsunuz (v{version}).",
    update_available: "Yeni sürüm v{latest} mevcut (mevcut: v{current}).\nŞimdi indirip güncellemek ister misiniz?",
    update_error: "Güncellemeler denetlenemedi.",
    update_download_failed: "Güncelleme indirilemedi veya uygulanamadı.",
    already_running: "Taskbar Volume Manager zaten sistem tepsisinde çalışıyor.",
};

pub fn strings(lang: Language) -> &'static Strings {
    match lang {
        Language::English => &EN,
        Language::Turkish => &TR,
    }
}
