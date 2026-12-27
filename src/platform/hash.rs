//! ダイジェスト。

use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

/// SHA-256 を、小文字の 16 進数で。
pub fn sha256(bytes: &[u8]) -> String {
    let mut digest = [0; 32];
    // SAFETY: 決まった値のハンドルに、長さの合った書き込み先を渡す。
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut digest) };
    // 失敗するのは、書き込み先の長さが違うときだけ。
    debug_assert!(status.is_ok(), "{status:?}");
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_of_a_known_text() {
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
