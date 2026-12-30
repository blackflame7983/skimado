//! Windows の DPAPI で、設定ファイルに書く URL を守る。
//!
//! 守った値も戻した値も、ログにも誤りの文にも出さない。

use crate::text;

use std::{fmt, ptr, slice};

use windows::Win32::{
    Foundation::{HLOCAL, LocalFree},
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};

/// DPAPI に添える、Skimado だけの決まったバイト列。
///
/// この並びを添えずに呼んでも戻せないので、設定ファイルだけを他所に写しても読めない。
/// exe の中にそのまま入っているので、同じ利用者で動く別のアプリまでは防げない。
/// 変えると、前に守ったものがすべて戻らなくなるので、末尾の版を上げること。
const ENTROPY: &[u8] = b"Skimado.calendar.url.v1";

/// 守られた文字を戻したもの。中身を `Debug` にもログにも出さない。
pub struct Secret(String);

impl Secret {
    /// 中身。使ったらすぐ捨てる。
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(..)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        // SAFETY: 0 は正しい UTF-8 なので、String の約束を壊さない。
        // 最適化で消されないように、1バイトずつ volatile で書く。
        unsafe { erase(self.0.as_bytes_mut()) };
    }
}

/// 使い終わったバイト列を 0 で埋める。読まれないようにするだけで、戻り値はない。
fn erase(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: 書き込み先は、借りている1バイト。
        unsafe { ptr::write_volatile(byte, 0) };
    }
}

/// 守れなかった理由。中身を含まない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtectError {
    /// base64 が壊れている。戻した中身が文字として読めないときも、これになる。
    Encoding,
    /// Windows が断った。別の PC か、別の利用者で守ったもの。
    Windows,
}

impl ProtectError {
    /// 利用者に見せる1行。URL を含まない。
    pub fn reason(self) -> &'static str {
        match self {
            Self::Encoding => text::calendar_server::url_broken(),
            // 別の PC や別の利用者で守ったものが多いが、ほかの理由とは見分けられないので断定しない。
            Self::Windows => text::calendar_server::url_other_pc(),
        }
    }
}

/// `text` を、この PC のこの利用者だけが戻せる形にして、base64 で返す。
pub fn protect(text: &str) -> Result<String, ProtectError> {
    seal(text.as_bytes(), ENTROPY)
}

/// `protect` の返した base64 を戻す。
pub fn unprotect(base64: &str) -> Result<Secret, ProtectError> {
    open(&decode(base64)?, ENTROPY)
}

/// `protect` の中身。`entropy` を選べるのは、試験のためだけ。
fn seal(plain: &[u8], entropy: &[u8]) -> Result<String, ProtectError> {
    let (plain, entropy) = (blob(plain)?, blob(entropy)?);
    let mut sealed = CRYPT_INTEGER_BLOB::default();
    // SAFETY: 渡す2つの blob が指す先は、呼び出しの間ずっと生きている。
    // 書き込み先はローカル変数で、書き込まれたバイト列は Allocated が必ず解放する。
    let result = unsafe {
        CryptProtectData(
            &plain,
            None,
            Some(&entropy),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut sealed,
        )
    };
    let sealed = Allocated(sealed);
    if let Err(error) = result {
        log::warn!("URL を守れません: {error}");
        return Err(ProtectError::Windows);
    }
    Ok(encode(sealed.bytes()))
}

/// `unprotect` の中身。`entropy` を選べるのは、試験のためだけ。
fn open(sealed: &[u8], entropy: &[u8]) -> Result<Secret, ProtectError> {
    let (sealed, entropy) = (blob(sealed)?, blob(entropy)?);
    let mut plain = CRYPT_INTEGER_BLOB::default();
    // SAFETY: 渡す2つの blob が指す先は、呼び出しの間ずっと生きている。
    // 書き込み先はローカル変数で、書き込まれたバイト列は Allocated が必ず解放する。
    // 説明の文字列は受け取らないので、ほかに解放するものはない。
    let result = unsafe {
        CryptUnprotectData(
            &sealed,
            None,
            Some(&entropy),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut plain,
        )
    };
    let plain = Allocated(plain);
    if let Err(error) = result {
        log::warn!("守られた URL を戻せません: {error}");
        return Err(ProtectError::Windows);
    }
    // 平文は、解放する前に String に写す。
    let text = str::from_utf8(plain.bytes()).map_err(|_| ProtectError::Encoding)?;
    Ok(Secret(text.to_owned()))
}

/// DPAPI に渡す、借りたバイト列の見出し。`bytes` より長生きさせてはいけない。
fn blob(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB, ProtectError> {
    Ok(CRYPT_INTEGER_BLOB {
        // 設定に書く URL なので、32ビットに収まらない長さは、そもそも中身が違う。
        cbData: u32::try_from(bytes.len()).map_err(|_| ProtectError::Encoding)?,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

/// DPAPI が確保したバイト列。どの終わり方でも解放する。
struct Allocated(CRYPT_INTEGER_BLOB);

impl Allocated {
    fn bytes(&self) -> &[u8] {
        if self.0.pbData.is_null() {
            return &[];
        }
        // SAFETY: DPAPI が成功したときに書いた、cbData バイトの並び。解放するのは Drop だけ。
        unsafe { slice::from_raw_parts(self.0.pbData, self.0.cbData as usize) }
    }
}

impl Drop for Allocated {
    fn drop(&mut self) {
        if self.0.pbData.is_null() {
            return;
        }
        // 戻した平文が、解放したあとのメモリに残らないようにする。
        // SAFETY: DPAPI が書いた cbData バイトで、書けるのはここだけ。
        erase(unsafe { slice::from_raw_parts_mut(self.0.pbData, self.0.cbData as usize) });
        // SAFETY: DPAPI が LocalAlloc で確保した値で、解放するのはここだけ。
        unsafe { LocalFree(Some(HLOCAL(self.0.pbData.cast()))) };
    }
}

/// base64 の文字。最後の6ビット2組は `+` と `/`。
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// バイト列を base64 にする。
fn encode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        // 3バイトを、6ビットずつ4文字に分ける。足りない分は 0 として詰め、`=` で埋める。
        let mut filled = [0_u8; 3];
        filled[..group.len()].copy_from_slice(group);
        let bits = u32::from(filled[0]) << 16 | u32::from(filled[1]) << 8 | u32::from(filled[2]);
        for slot in 0..4 {
            text.push(match slot <= group.len() {
                true => char::from(ALPHABET[(bits >> (18 - slot * 6) & 0b11_1111) as usize]),
                false => '=',
            });
        }
    }
    text
}

/// base64 をバイト列に戻す。
fn decode(text: &str) -> Result<Vec<u8>, ProtectError> {
    let text = text.as_bytes();
    // 4文字ずつでなければ、長さだけで壊れているとわかる。
    if !text.len().is_multiple_of(4) {
        return Err(ProtectError::Encoding);
    }
    let groups = text.len() / 4;
    let mut bytes = Vec::with_capacity(groups * 3);
    for (index, group) in text.chunks(4).enumerate() {
        // `=` で埋められるのは、最後の組の、3文字目と4文字目だけ。
        let padding = group.iter().rev().take_while(|&&byte| byte == b'=').count();
        if padding > 2 || (padding > 0 && index + 1 != groups) {
            return Err(ProtectError::Encoding);
        }
        let mut bits = 0_u32;
        for &byte in &group[..4 - padding] {
            bits = bits << 6 | u32::from(digit(byte).ok_or(ProtectError::Encoding)?);
        }
        // 埋めた文字の分だけ、ビットを左に寄せて、戻るバイトを減らす。
        bits <<= 6 * padding;
        let filled = [(bits >> 16) as u8, (bits >> 8) as u8, bits as u8];
        // 捨てるビットが 0 でなければ、encode が作った並びではない。
        // ここを通すと、壊れた設定が DPAPI まで届いて、誤りの理由が Windows に化ける。
        if filled[3 - padding..].iter().any(|&byte| byte != 0) {
            return Err(ProtectError::Encoding);
        }
        bytes.extend_from_slice(&filled[..3 - padding]);
    }
    Ok(bytes)
}

/// base64 の1文字が表す6ビット。base64 の文字でなければ `None`。
const fn digit(byte: u8) -> Option<u8> {
    Some(match byte {
        b'A'..=b'Z' => byte - b'A',
        b'a'..=b'z' => byte - b'a' + 26,
        b'0'..=b'9' => byte - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_protected_url_comes_back() {
        for text in [
            "",
            "https://example.com/calendar/basic.ics",
            "https://example.com/予定表/日本の祝日.ics?key=あ",
            &"x".repeat(4_000),
        ] {
            let sealed = protect(text).unwrap();
            assert_eq!(unprotect(&sealed).unwrap().expose(), text, "{}", text.len());
        }
    }

    #[test]
    fn another_entropy_cannot_open_it() {
        let sealed = seal(b"https://example.com/basic.ics", b"Skimado.other.v1").unwrap();
        let bytes = decode(&sealed).unwrap();
        assert_eq!(open(&bytes, ENTROPY).unwrap_err(), ProtectError::Windows);
        assert_eq!(
            open(&bytes, b"Skimado.other.v1").unwrap().expose(),
            "https://example.com/basic.ics",
            "合い言葉が同じなら戻る"
        );
    }

    #[test]
    fn a_broken_base64_is_an_encoding_error() {
        for broken in [
            "Zm9", "Zm9vY", "Zm9v!!!!", "Z=9v", "Zg=v", "Z===", "=Zm9", "Zm9v====",
        ] {
            assert_eq!(
                unprotect(broken).unwrap_err(),
                ProtectError::Encoding,
                "{broken}"
            );
        }
    }

    #[test]
    fn a_base64_with_leftover_bits_is_an_encoding_error() {
        // 捨てるビットが 0 でない並び。甘く読むと "Zg==" と同じ1バイトになってしまう。
        for broken in ["Zh==", "Zj==", "Zm9=", "Zm+="] {
            assert_eq!(
                decode(broken).unwrap_err(),
                ProtectError::Encoding,
                "{broken}"
            );
        }
        assert_eq!(decode("Zg==").unwrap(), b"f", "正しい並びは通る");
        assert_eq!(decode("Zm8=").unwrap(), b"fo");
    }

    #[test]
    fn a_base64_that_is_not_dpapi_data_is_a_windows_error() {
        assert_eq!(
            unprotect("Zm9vYmFy").unwrap_err(),
            ProtectError::Windows,
            "長さは正しいが、DPAPI の中身ではない"
        );
    }

    #[test]
    fn debug_does_not_show_the_secret() {
        let secret = unprotect(&protect("https://example.com/basic.ics").unwrap()).unwrap();
        let shown = format!("{secret:?}");
        assert_eq!(shown, "Secret(..)");
        assert!(!shown.contains("example"), "{shown}");
    }

    #[test]
    fn protecting_twice_gives_different_text() {
        let text = "https://example.com/basic.ics";
        assert_ne!(protect(text).unwrap(), protect(text).unwrap());
    }

    #[test]
    fn base64_matches_the_known_values() {
        for (plain, base64) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(encode(plain.as_bytes()), base64, "{plain}");
            assert_eq!(decode(base64).unwrap(), plain.as_bytes(), "{base64}");
        }
        // 下位の6ビットまで使う並び。
        assert_eq!(encode(&[0xff, 0xef, 0xbf]), "/++/");
        assert_eq!(decode("/++/").unwrap(), [0xff, 0xef, 0xbf]);
    }

    #[test]
    fn base64_comes_back_for_every_length() {
        for length in 0..=300_usize {
            // 長さごとに、全部のバイトの値が混ざるように作る。
            let bytes: Vec<u8> = (0..length).map(|at| (at * 7 + length) as u8).collect();
            let text = encode(&bytes);
            assert!(text.len().is_multiple_of(4), "{length}: {}", text.len());
            assert_eq!(decode(&text).unwrap(), bytes, "{length}");
        }
    }
}
