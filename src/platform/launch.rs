//! 起動先を、エクスプローラーで開くのと同じ仕組みで開く。

use std::path::Path;

use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        UI::{
            Shell::{
                CommandLineToArgvW, SEE_MASK_CLASSNAME, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
                SHELLEXECUTEINFOW, ShellExecuteExW,
            },
            WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL},
        },
    },
    core::{HSTRING, PCWSTR, Result, w},
};

use super::com::Apartment;

/// 実行ファイル、ファイル、フォルダー、URL、`shell:AppsFolder\<AUMID>` のどれかを開く。
///
/// 起動先が応答するまで戻らないことがあるので、バックグラウンドのスレッドから呼ぶ。
pub fn launch(path: &str, args: &[String]) -> Result<()> {
    execute(path, args, None)
}

/// 文章のファイルを、`.txt` と同じアプリで開く。
///
/// 拡張子に任せると、開けるアプリがいくつもあるとき、アプリを選ぶ画面が毎回出る。
pub fn open_text(path: &Path) -> Result<()> {
    execute(&path.to_string_lossy(), &[], Some(w!(".txt")))
}

/// `class` を渡すと、`path` の拡張子ではなく、その種類のファイルとして開く。
fn execute(path: &str, args: &[String], class: Option<PCWSTR>) -> Result<()> {
    let _com = Apartment::enter()?;
    let file = HSTRING::from(path);
    let parameters = HSTRING::from(command_line(args));
    let directory = working_dir(path).map(HSTRING::from);

    // ドックは前面にならないので、起動したアプリは、許可がないと前面に出られない。動いている
    // 別のプロセスに引き継ぐアプリもあるので、相手を決めずに許可する。
    // SAFETY: ポインターを渡さない。
    if let Err(error) = unsafe { AllowSetForegroundWindow(ASFW_ANY) } {
        log::debug!("起動先に前面化を許可できませんでした: {error}");
    }
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // 呼び出し元のスレッドにはメッセージループがないので、終わるまで待たせる。
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | class.map_or(0, |_| SEE_MASK_CLASSNAME),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        lpDirectory: directory
            .as_ref()
            .map_or(PCWSTR::null(), |dir| PCWSTR(dir.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        lpClass: class.unwrap_or_default(),
        ..Default::default()
    };
    // SAFETY: cbSize は info の大きさと同じ。文字列はどれも、呼び出しのあとまで生きている。
    unsafe { ShellExecuteExW(&mut info) }
}

/// エクスプローラーは、開くもののあるフォルダーを作業フォルダーにする。
///
/// URL や `shell:` のように、場所を持たないものは `None`。
fn working_dir(path: &str) -> Option<&Path> {
    let path = Path::new(path);
    path.is_absolute().then(|| path.parent()).flatten()
}

/// 起動先が同じ引数の並びに戻せる、1本の文字列を作る。
pub fn command_line(args: &[String]) -> String {
    args.iter()
        .map(|arg| quote(arg))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `CommandLineToArgvW` の規則に合わせて引用する。
///
/// 円記号は、二重引用符の直前に並ぶときだけ特別な意味を持つ。
fn quote(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\x0b', '"']) {
        return arg.to_owned();
    }
    let mut quoted = String::from('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        if c == '"' {
            quoted.extend(std::iter::repeat_n('\\', backslashes + 1));
        }
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
        quoted.push(c);
    }
    quoted.extend(std::iter::repeat_n('\\', backslashes));
    quoted.push('"');
    quoted
}

/// `command_line` で作った1本の文字列を、引数の並びに戻す。起動先が読むときと、同じ規則で分ける。
pub fn arguments(command_line: &str) -> Vec<String> {
    // 先頭は実行ファイルの名前として、別の規則で読まれる。
    let text = HSTRING::from(format!("app.exe {command_line}"));
    let mut count = 0;
    // SAFETY: text は呼び出しのあとまで生きている。
    let args = unsafe { CommandLineToArgvW(&text, &mut count) };
    if args.is_null() {
        return Vec::new();
    }
    // SAFETY: 返った配列は count 個の文字列を指す。写し終えてから、1回だけ解放する。
    unsafe {
        let list = std::slice::from_raw_parts(args, count as usize)
            .iter()
            .skip(1)
            .map(|arg| String::from_utf16_lossy(arg.as_wide()))
            .collect();
        LocalFree(Some(HLOCAL(args.cast())));
        list
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;

    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|&arg| arg.to_owned()).collect()
    }

    #[test]
    fn plain_arguments_stay_as_written() {
        let args = strings(&["https://www.youtube.com/", "--flag", r"C:\dir\"]);
        assert_eq!(
            command_line(&args),
            r"https://www.youtube.com/ --flag C:\dir\"
        );
        assert_eq!(command_line(&[]), "");
    }

    #[test]
    fn spaces_quotes_and_trailing_backslashes_are_escaped() {
        let quoted = |arg: &str| command_line(&strings(&[arg]));
        assert_eq!(quoted("a b"), r#""a b""#);
        assert_eq!(quoted(""), r#""""#);
        assert_eq!(quoted(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(quoted(r"C:\my dir\"), r#""C:\my dir\\""#);
        assert_eq!(quoted(r#"\\"x"#), r#""\\\\\"x""#);
    }

    #[test]
    fn line_splits_back_into_the_same_arguments() {
        let args = strings(&[
            "",
            "plain",
            "a b",
            "tab\there",
            "line\nbreak",
            r"C:\my dir\",
            r"C:\dir\",
            r#"""#,
            r#"a\"b"#,
            r#"a\\" b\\"#,
            r"\\server\share name\\",
            "日本語 の引数",
        ]);
        assert_eq!(arguments(&command_line(&args)), args);
        for arg in args {
            let args = [arg];
            assert_eq!(arguments(&command_line(&args)), args);
        }
        assert_eq!(arguments(&command_line(&[])), strings(&[]));
    }

    #[test]
    fn typed_line_becomes_the_arguments_the_app_gets() {
        for (line, args) in [
            ("", &[][..]),
            ("  ", &[]),
            (
                "--flag  https://a.example/?q=1 ",
                &["--flag", "https://a.example/?q=1"],
            ),
            (r#"-n "C:\my dir" x"#, &["-n", r"C:\my dir", "x"]),
            (r#"--dir="C:\my dir""#, &[r"--dir=C:\my dir"]),
        ] {
            assert_eq!(arguments(line), args, "{line}");
        }
    }

    #[test]
    fn only_paths_with_a_location_set_the_working_dir() {
        let dir = |path| working_dir(path).map(|dir| dir.to_str().unwrap());
        assert_eq!(dir(r"C:\Tools\app.exe"), Some(r"C:\Tools"));
        assert_eq!(dir(r"C:\"), None);
        assert_eq!(dir("https://www.youtube.com/watch"), None);
        assert_eq!(dir("ms-settings:display"), None);
        assert_eq!(dir(r"shell:AppsFolder\Vendor.App_id!App"), None);
        assert_eq!(dir("notepad.exe"), None);
    }

    #[test]
    fn missing_target_is_an_error() {
        let error = launch(r"C:\Skimado-no-such-dir\app.exe", &[]).unwrap_err();
        assert_eq!(error.code(), ERROR_FILE_NOT_FOUND.to_hresult());
    }
}
