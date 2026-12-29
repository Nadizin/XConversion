use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AppLanguage {
    #[default]
    System,
    PtBr,
    En,
}

impl AppLanguage {
    pub const ALL: &'static [AppLanguage] = &[
        AppLanguage::System,
        AppLanguage::PtBr,
        AppLanguage::En,
    ];

    pub fn resolve_with_system(self, system_tag: Option<&str>) -> ResolvedLanguage {
        match self {
            AppLanguage::PtBr => ResolvedLanguage::PtBr,
            AppLanguage::En => ResolvedLanguage::En,
            AppLanguage::System => {
                let is_pt = system_tag
                    .map(|s| s.trim().to_ascii_lowercase().starts_with("pt"))
                    .unwrap_or(false);
                if is_pt {
                    ResolvedLanguage::PtBr
                } else {
                    ResolvedLanguage::En
                }
            }
        }
    }

    pub fn resolve(self) -> ResolvedLanguage {
        self.resolve_with_system(detect_system_language_tag().as_deref())
    }

    pub fn label(self, lang: ResolvedLanguage) -> &'static str {
        match self {
            AppLanguage::System => lang.pick("Sistema", "System"),
            AppLanguage::PtBr => "Português",
            AppLanguage::En => "English",
        }
    }
}

impl fmt::Display for AppLanguage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppLanguage::System => f.write_str("Sistema / System"),
            AppLanguage::PtBr => f.write_str("Português (BR)"),
            AppLanguage::En => f.write_str("English"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResolvedLanguage {
    PtBr,
    En,
}

impl ResolvedLanguage {
    #[inline]
    pub fn pick<'a>(self, pt: &'a str, en: &'a str) -> &'a str {
        match self {
            ResolvedLanguage::PtBr => pt,
            ResolvedLanguage::En => en,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            ResolvedLanguage::PtBr => "Português (BR)",
            ResolvedLanguage::En => "English",
        }
    }
}

pub fn detect_system_language_tag() -> Option<String> {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetUserDefaultLocaleName(lp_locale_name: *mut u16, cch_locale_name: i32) -> i32;
        }
        let mut buf = [0u16; 85];
        let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        if len > 1 {
            let slice = &buf[..(len as usize).saturating_sub(1)];
            let s = String::from_utf16_lossy(slice);
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
        None
    }
    #[cfg(all(unix, not(target_os = "android")))]
    {
        for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(val) = std::env::var(key) {
                let trimmed = val.trim();
                if !trimmed.is_empty()
                    && !trimmed.eq_ignore_ascii_case("C")
                    && !trimmed.eq_ignore_ascii_case("POSIX")
                    && !trimmed.to_ascii_lowercase().starts_with("c.")
                {
                    return Some(trimmed.to_string());
                }
            }
        }
        None
    }
    #[cfg(target_os = "android")]
    {
        None
    }
}
