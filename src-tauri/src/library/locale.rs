//! 收集箱默认名字要看界面语言；设置为“跟随系统”时查系统的首选语言。

use crate::state::settings::Language;

pub fn lang_is_zh(lang: Language) -> bool {
    match lang {
        Language::ZhCn => true,
        Language::En => false,
        Language::System => system_is_zh(),
    }
}

#[cfg(target_os = "macos")]
fn system_is_zh() -> bool {
    use objc2_foundation::NSLocale;
    NSLocale::preferredLanguages()
        .firstObject()
        .is_some_and(|s| s.to_string().starts_with("zh"))
}

#[cfg(windows)]
fn system_is_zh() -> bool {
    use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
    // LANGID 的低 10 位是主语言；0x04 是中文。
    let id = unsafe { GetUserDefaultUILanguage() };
    id & 0x3ff == 0x04
}

#[cfg(not(any(target_os = "macos", windows)))]
fn system_is_zh() -> bool {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .is_some_and(|v| v.starts_with("zh"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_language_wins() {
        assert!(lang_is_zh(Language::ZhCn));
        assert!(!lang_is_zh(Language::En));
        // 跟随系统：只要不崩。
        let _ = lang_is_zh(Language::System);
    }
}
