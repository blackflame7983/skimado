//! 画面の言語。

use windows::Win32::Globalization::GetUserDefaultUILanguage;

use crate::text::{self, Language};

/// これからの文を、`chosen` の言語にする。`None` なら、Windows の表示言語に合わせる。前と同じなら `false`。
pub fn follow(chosen: Option<Language>) -> bool {
    text::speak(chosen.unwrap_or_else(|| {
        // SAFETY: 引数のない関数で、言語の番号を値で返す。
        nearest(unsafe { GetUserDefaultUILanguage() })
    }))
}

/// Windows の言語の番号 `id` に合う言語。訳していない言語なら、英語。
///
/// 繁体字の中国語も、英語にする。簡体字とは、字も言葉も違う。
fn nearest(id: u16) -> Language {
    // 下の 10 ビットが言語で、残りが地域。
    match (id & 0x3ff, id >> 10) {
        (0x11, _) => Language::Japanese,
        // 地域なし、中国、シンガポール。
        (0x04, 0 | 2 | 4) => Language::SimplifiedChinese,
        _ => Language::English,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_language_is_chosen_for_windows() {
        for (id, language) in [
            (0x0411, Language::Japanese),
            (0x0409, Language::English),
            (0x0809, Language::English),
            (0x040c, Language::English),
            (0x0804, Language::SimplifiedChinese),
            (0x1004, Language::SimplifiedChinese),
            (0x0004, Language::SimplifiedChinese),
            // 台湾、香港、マカオ、地域のない繁体字。
            (0x0404, Language::English),
            (0x0c04, Language::English),
            (0x1404, Language::English),
            (0x7c04, Language::English),
        ] {
            assert_eq!(nearest(id), language, "{id:x}");
        }
    }

    #[test]
    fn the_chosen_language_comes_before_windows() {
        for language in Language::ALL {
            follow(Some(language));
            assert_eq!(text::language(), language);
        }
    }
}
