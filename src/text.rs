//! 画面に出す文。`locales/` のファイルから、ビルドのときに作る（`build/text.rs`）。

// 1つずつの言葉なので、値が多い文もある。
#![allow(clippy::too_many_arguments)]

#[cfg(not(test))]
use std::sync::atomic::{AtomicU8, Ordering};

use serde::Deserialize;

/// 画面の言語。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Language {
    #[serde(rename = "ja")]
    Japanese,
    #[serde(rename = "en")]
    English,
    #[serde(rename = "zh-CN")]
    SimplifiedChinese,
}

impl Language {
    pub const ALL: [Self; 3] = [Self::Japanese, Self::English, Self::SimplifiedChinese];

    /// 設定ファイルに書く名前。`gpui-kit` の言語の名前も同じ。
    pub fn key(self) -> &'static str {
        match self {
            Self::Japanese => "ja",
            Self::English => "en",
            Self::SimplifiedChinese => "zh-CN",
        }
    }

    /// その言語での、言語の名前。読めない言語になっても、元に戻せるように、訳さない。
    pub fn name(self) -> &'static str {
        match self {
            Self::Japanese => "日本語",
            Self::English => "English",
            Self::SimplifiedChinese => "简体中文",
        }
    }
}

/// 今の言語の、`Language::ALL` の中の番号。
#[cfg(not(test))]
static LANGUAGE: AtomicU8 = AtomicU8::new(0);

#[cfg(not(test))]
pub fn language() -> Language {
    Language::ALL[usize::from(LANGUAGE.load(Ordering::Relaxed))]
}

/// これからの文の言語を変える。前と同じなら `false`。
#[cfg(not(test))]
pub fn speak(language: Language) -> bool {
    LANGUAGE.swap(language as u8, Ordering::Relaxed) != language as u8
}

#[cfg(test)]
pub use tests::{language, speak};

/// 定数の表に入れておいて、描くときに呼ぶ。
pub type Label = fn() -> &'static str;

/// 言葉を並べた文。
pub fn listed(words: &[impl AsRef<str>]) -> String {
    let words: Vec<_> = words.iter().map(AsRef::as_ref).collect();
    words.join(list::separator())
}

include!(concat!(env!("OUT_DIR"), "/text.rs"));

#[cfg(test)]
pub mod tests {
    use std::cell::Cell;

    use super::*;

    thread_local! {
        /// この試験だけの言語。ほかの試験は、同時に別のスレッドで動く。
        static LANGUAGE: Cell<Language> = const { Cell::new(Language::Japanese) };
    }

    pub fn language() -> Language {
        LANGUAGE.get()
    }

    pub fn speak(language: Language) -> bool {
        LANGUAGE.replace(language) != language
    }

    #[test]
    fn a_text_follows_the_language_and_the_count() {
        assert_eq!(page::columns(1), "1 列");
        assert!(speak(Language::English));
        assert_eq!([page::columns(1), page::columns(12)], ["1 col", "12 cols"]);
        assert!(!speak(Language::English), "変わらない");
    }
}
