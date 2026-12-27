//! Windows の起動時に Skimado を始めるかどうか。状態はレジストリだけが持つ。

use std::{
    env,
    ffi::{OsStr, OsString},
    io,
    os::windows::ffi::{OsStrExt as _, OsStringExt as _},
};

use windows::{
    Win32::{
        Foundation::ERROR_FILE_NOT_FOUND,
        System::Registry::{
            HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
            RegSetKeyValueW,
        },
    },
    core::{PCWSTR, Result, w},
};

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const VALUE: PCWSTR = w!("Skimado");

/// 今の実行ファイルが登録されているか。別の場所の Skimado が登録されていても `false`。
pub fn is_enabled() -> bool {
    is_registered(RUN_KEY)
}

pub fn set(enabled: bool) -> Result<()> {
    register(RUN_KEY, enabled)
}

fn is_registered(key: PCWSTR) -> bool {
    let (Some(registered), Ok(command)) = (read(key), command()) else {
        return false;
    };
    registered.eq_ignore_ascii_case(command)
}

fn register(key: PCWSTR, enabled: bool) -> Result<()> {
    if enabled {
        return write(key, &command()?);
    }
    // SAFETY: key と VALUE は NUL で終わる定数。
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, VALUE) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        status => status.ok(),
    }
}

/// 登録する文字列。空白を含むパスが途中で切られないように、引用符で囲む。
fn command() -> io::Result<OsString> {
    let mut command = OsString::from("\"");
    command.push(env::current_exe()?);
    command.push("\"");
    Ok(command)
}

/// 登録されている文字列。値がないか、文字列でなければ `None`。
fn read(key: PCWSTR) -> Option<OsString> {
    let mut size = 0;
    // SAFETY: key と VALUE は NUL で終わる定数。書き込み先を渡さないと、必要なバイト数だけが返る。
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            VALUE,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    let mut text = vec![0_u16; (size as usize).div_ceil(2)];
    // SAFETY: 書き込み先は text で、size バイト以上ある。
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            VALUE,
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    let end = text.iter().position(|&unit| unit == 0)?;
    Some(OsString::from_wide(&text[..end]))
}

/// キーがなければ作る。
fn write(key: PCWSTR, text: &OsStr) -> Result<()> {
    let text: Vec<u16> = text.encode_wide().chain([0]).collect();
    // SAFETY: key と VALUE は NUL で終わる定数。渡す大きさは、終わりの NUL を含む text の大きさ。
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key,
            VALUE,
            REG_SZ.0,
            Some(text.as_ptr().cast()),
            size_of_val(&text[..]) as u32,
        )
    }
    .ok()
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Registry::RegDeleteTreeW;

    use super::*;

    /// 利用者の `Run` の代わりに使うキー。破棄すると消える。
    struct TestKey(PCWSTR);

    impl Drop for TestKey {
        fn drop(&mut self) {
            // SAFETY: キーの名前は NUL で終わる定数。
            let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, self.0) };
        }
    }

    #[test]
    fn turns_on_and_off() {
        let key = TestKey(w!(r"Software\SkimadoTest-on-off"));
        assert!(!is_registered(key.0));
        register(key.0, false).expect("登録がなくても、オフにできる");

        register(key.0, true).unwrap();
        assert!(is_registered(key.0));
        let exe = env::current_exe().unwrap();
        assert_eq!(
            read(key.0).unwrap(),
            OsString::from(format!("\"{}\"", exe.display()))
        );

        register(key.0, false).unwrap();
        assert!(!is_registered(key.0));
        assert_eq!(read(key.0), None);
    }

    #[test]
    fn another_path_counts_as_off_until_turned_on() {
        let key = TestKey(w!(r"Software\SkimadoTest-other-path"));
        write(key.0, OsStr::new(r#""C:\old place\skimado.exe""#)).unwrap();
        assert!(!is_registered(key.0));
        register(key.0, true).unwrap();
        assert!(is_registered(key.0));
    }
}
