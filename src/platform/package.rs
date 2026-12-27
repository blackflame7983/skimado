//! Store から入れたもの（MSIX のパッケージ）として動いているときの違い。

use std::{env, path::PathBuf};

use windows::{
    Win32::{Foundation::ERROR_SUCCESS, Storage::Packaging::Appx::GetCurrentPackageFamilyName},
    core::PWSTR,
};

/// `packaging/AppxManifest.xml` の `ExecutionAlias`。
const ALIAS: &str = "skimado.exe";

/// パッケージの名前。版が変わっても同じ。パッケージの外で動いていれば `None`。
pub fn family() -> Option<String> {
    let mut length = 0;
    // SAFETY: 書き込み先を渡さないと、必要な長さだけが返る。
    let _ = unsafe { GetCurrentPackageFamilyName(&mut length, None) };
    let mut name = vec![0_u16; length as usize];
    let buffer = PWSTR(name.as_mut_ptr());
    // SAFETY: 書き込み先は name で、length 文字分ある。
    let status = unsafe { GetCurrentPackageFamilyName(&mut length, Some(buffer)) };
    // 長さは、終わりの NUL を含む。
    (status == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&name[..length as usize - 1]))
}

/// 設定とテーマを置くフォルダー。
///
/// パッケージの中から `%APPDATA%` に書くと、Windows が別の場所に移す。エディターなど、ほかの
/// アプリからは見えなくなるので、移されない場所に置く。
pub fn settings_dir() -> Option<PathBuf> {
    match family() {
        Some(family) => own_dir(&family, "LocalState"),
        None => dir("APPDATA"),
    }
}

/// ログと、次の起動に残す控えを置くフォルダー。
pub fn records_dir() -> Option<PathBuf> {
    match family() {
        Some(family) => own_dir(&family, "LocalCache"),
        None => dir("LOCALAPPDATA"),
    }
}

/// 更新しても変わらない、`skimado.exe` の場所。ほかのアプリに覚えさせるときに使う。
///
/// パッケージの中の実行ファイルは、版の名前が付いたフォルダーにある。代わりに、Windows が作る
/// 実行エイリアスを使う。
pub fn lasting_exe() -> Option<PathBuf> {
    match family() {
        Some(_) => {
            let local = PathBuf::from(env::var_os("LOCALAPPDATA")?);
            Some(local.join(r"Microsoft\WindowsApps").join(ALIAS))
        }
        None => env::current_exe().ok(),
    }
}

/// パッケージごとのフォルダー。アンインストールすると、Windows が消す。
fn own_dir(family: &str, name: &str) -> Option<PathBuf> {
    let local = PathBuf::from(env::var_os("LOCALAPPDATA")?);
    Some(local.join("Packages").join(family).join(name))
}

fn dir(variable: &str) -> Option<PathBuf> {
    Some(PathBuf::from(env::var_os(variable)?).join("Skimado"))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn files_go_to_the_usual_folders_outside_a_package() {
        assert_eq!(family(), None);
        assert!(settings_dir().unwrap().ends_with(r"Roaming\Skimado"));
        assert!(records_dir().unwrap().ends_with(r"Local\Skimado"));
        assert_eq!(lasting_exe(), env::current_exe().ok());
    }

    /// 外から見えるかは、出てきた場所を、別のプロセスで確かめる。
    #[test]
    #[ignore = "パッケージの中で動かす"]
    fn files_go_to_the_folders_of_the_package() {
        let family = family().expect("パッケージの外で動いている");
        for dir in [settings_dir(), records_dir()] {
            let file = dir.unwrap().join("skimado-test.txt");
            assert!(file.to_string_lossy().contains(&family));
            fs::write(&file, "test").unwrap();
            println!("{}", file.display());
        }
        println!("{}", lasting_exe().unwrap().display());
    }
}
