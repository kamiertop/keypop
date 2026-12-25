//! 轻量级中英文切换（无外部依赖）。
//!
//! 语言选择优先级：配置项 `language`（`zh-CN` / `en`）→ 环境变量 `LC_ALL` / `LC_MESSAGES` / `LANG`。

use std::sync::atomic::{AtomicU8, Ordering};

use crate::proto::Language;

const LANG_ZH: u8 = 0;
const LANG_EN: u8 = 1;

static CURRENT: AtomicU8 = AtomicU8::new(LANG_ZH);
static INITIALIZED: AtomicU8 = AtomicU8::new(0);

/// 解析系统环境语言字符串，以 `zh` 开头视为中文，否则为英文。
pub fn is_zh_locale(locale: Option<&str>) -> bool {
    locale
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_some_and(|s| s.to_ascii_lowercase().starts_with("zh"))
}

/// 读取当前环境变量判断是否中文环境。
pub fn system_is_zh() -> bool {
    let raw = std::env::var("LC_ALL")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("LC_MESSAGES").ok().filter(|s| !s.is_empty()))
        .or_else(|| std::env::var("LANG").ok().filter(|s| !s.is_empty()));
    is_zh_locale(raw.as_deref())
}

/// 根据配置更新全局语言。
pub fn set(lang: Language) {
    let zh = match lang {
        Language::Auto => system_is_zh(),
        Language::ZhCn => true,
        Language::En => false,
    };
    CURRENT.store(if zh { LANG_ZH } else { LANG_EN }, Ordering::Relaxed);
    INITIALIZED.store(1, Ordering::Relaxed);
}

/// 当前是否为中文。
pub fn is_zh() -> bool {
    if INITIALIZED.load(Ordering::Relaxed) == 0 {
        set(Language::Auto);
    }
    CURRENT.load(Ordering::Relaxed) == LANG_ZH
}

/// 返回当前语言对应的静态文案。
#[inline]
pub fn t(zh: &'static str, en: &'static str) -> &'static str {
    if is_zh() { zh } else { en }
}

/// 返回当前语言对应的 `String`。
#[inline]
pub fn ts(zh: &'static str, en: &'static str) -> String {
    t(zh, en).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_detection_handles_zh_and_en() {
        assert!(is_zh_locale(Some("zh_CN.UTF-8")));
        assert!(is_zh_locale(Some("zh-CN")));
        assert!(is_zh_locale(Some("ZH_TW.UTF-8")));
        assert!(!is_zh_locale(Some("en_US.UTF-8")));
        assert!(!is_zh_locale(Some("C")));
        assert!(!is_zh_locale(Some("")));
        assert!(!is_zh_locale(None));
    }

    #[test]
    fn explicit_language_overrides_env() {
        let prev = CURRENT.load(Ordering::Relaxed);
        let prev_init = INITIALIZED.load(Ordering::Relaxed);

        set(Language::En);
        assert!(!is_zh());
        assert_eq!(t("中文", "English"), "English");

        set(Language::ZhCn);
        assert!(is_zh());
        assert_eq!(t("中文", "English"), "中文");

        CURRENT.store(prev, Ordering::Relaxed);
        INITIALIZED.store(prev_init, Ordering::Relaxed);
    }
}
