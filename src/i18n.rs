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
    pub menu_exit: &'static str,
    pub master_volume: &'static str,
    pub muted: &'static str,
    pub no_audio: &'static str,
    pub tooltip_enabled: &'static str,
    pub tooltip_disabled: &'static str,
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
    menu_exit: "Exit",
    master_volume: "Master Volume",
    muted: "Muted",
    no_audio: "No audio",
    tooltip_enabled: "Taskbar Volume Manager (Active - Click to pause)",
    tooltip_disabled: "Taskbar Volume Manager (Paused - Click to resume)",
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
    menu_exit: "Çıkış",
    master_volume: "Ana Ses",
    muted: "Sessiz",
    no_audio: "Ses yok",
    tooltip_enabled: "Taskbar Volume Manager (Etkin - Durdurmak için tıkla)",
    tooltip_disabled: "Taskbar Volume Manager (Devre Dışı - Başlatmak için tıkla)",
};

pub fn strings(lang: Language) -> &'static Strings {
    match lang {
        Language::English => &EN,
        Language::Turkish => &TR,
    }
}
