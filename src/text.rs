//! The little text the component shows outside the WebView: status items,
//! notifications and errors. The WebView page runs its own catalog, so only
//! these strings need the IDE UI language here.

use openidea_plugin::host;
use std::sync::atomic::{AtomicU8, Ordering};

/// 0 = follow the IDE, 1 = Chinese, 2 = English. The WebView can pin a
/// language of its own, and the status bar must then speak the same one.
static OVERRIDE: AtomicU8 = AtomicU8::new(0);

pub fn set_override(lang: &str) {
    OVERRIDE.store(
        match lang {
            "zh" => 1,
            "en" => 2,
            _ => 0,
        },
        Ordering::Relaxed,
    );
}

/// True when the text this component writes should be Chinese.
pub fn is_zh() -> bool {
    match OVERRIDE.load(Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => host::locale().to_ascii_lowercase().starts_with("zh"),
    }
}

/// Pick the Chinese or English literal for the current IDE UI language.
pub fn pick(zh: &'static str, en: &'static str) -> &'static str {
    if is_zh() { zh } else { en }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    #[test]
    fn follows_the_ide_language() {
        let h = MockHost::install().with_capabilities(&["storage"]);
        h.set_locale("en");
        assert!(!is_zh());
        assert_eq!(pick("刷新", "Refresh"), "Refresh");
        h.set_locale("zh-CN");
        assert!(is_zh());
        assert_eq!(pick("刷新", "Refresh"), "刷新");
    }
}
