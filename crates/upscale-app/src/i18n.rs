use app_config::AppLanguage;

/// Zero-allocation bilingual UI string selector (`English` / `Tiếng Việt`).
#[inline]
pub fn tr(lang: AppLanguage, en: &'static str, vi: &'static str) -> &'static str {
    match lang {
        AppLanguage::En => en,
        AppLanguage::Vi => vi,
    }
}
