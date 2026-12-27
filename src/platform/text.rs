//! 探すときの、文字の比べ方。

use windows::Win32::Globalization::{
    LCMAP_FULLWIDTH, LCMAP_KATAKANA, LCMAP_LOWERCASE, LCMapStringEx, LOCALE_NAME_INVARIANT,
};

/// 大文字と小文字、全角と半角、ひらがなとカタカナの違いをなくす。
///
/// 半角の濁音は2文字なので、全角にそろえる。
pub fn fold(text: &str) -> String {
    let flags = LCMAP_FULLWIDTH | LCMAP_KATAKANA | LCMAP_LOWERCASE;
    let source: Vec<u16> = text.encode_utf16().collect();
    // 全角にすると、短くなることはあっても、長くはならない。
    let mut folded = vec![0; source.len()];
    // SAFETY: 渡す文字列と書き込み先は、長さの分かるローカル変数。
    let written = unsafe {
        LCMapStringEx(
            LOCALE_NAME_INVARIANT,
            flags,
            &source,
            Some(&mut folded),
            None,
            None,
            Default::default(),
        )
    };
    folded.truncate(written.try_into().unwrap_or_default());
    String::from_utf16_lossy(&folded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_that_look_alike_become_the_same() {
        for (a, b) in [
            ("Visual Studio Code", "ｖｉｓｕａｌ　ｓｔｕｄｉｏ　ｃｏｄｅ"),
            ("ﾌﾞﾗｳｻﾞ", "ブラウザ"),
            ("でんたく", "デンタク"),
            ("ÉCOLE", "école"),
            ("(1)", "（１）"),
        ] {
            assert_eq!(fold(a), fold(b));
        }
        assert_ne!(fold("カ"), fold("ガ"));
        assert_ne!(fold("a"), fold("b"));
        assert_eq!(fold(""), "");
        assert_eq!(fold("電卓😀"), "電卓😀");
    }
}
