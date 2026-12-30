//! 画面に出す文。`locales/` のファイルから、ビルドのときに作る（`build/text.rs`）。

// 1つずつの言葉なので、値が多い文もある。
#![allow(clippy::too_many_arguments)]

/// 定数の表に入れておいて、描くときに呼ぶ。
pub type Label = fn() -> &'static str;

/// 言葉を並べた文。
pub fn listed(words: &[impl AsRef<str>]) -> String {
    let words: Vec<_> = words.iter().map(AsRef::as_ref).collect();
    words.join(list::separator())
}

include!(concat!(env!("OUT_DIR"), "/text.rs"));
