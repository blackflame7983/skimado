//! 製品の公式のコマンドを、画面を出さずに動かす。

use std::{
    env,
    io::{self, ErrorKind, Read as _},
    os::windows::process::CommandExt as _,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

/// これより長くかかれば、固まったとみなす。
pub const LIMIT: Duration = Duration::from_secs(20);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `name` のコマンドを、`PATH` から探す。なければ、`others` のうち、あるもの。
pub fn find(name: &str, others: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    let in_path = env::split_paths(&path)
        .flat_map(|folder| ["exe", "cmd"].map(|kind| folder.join(name).with_extension(kind)));
    in_path.chain(others).find(|path| path.is_file())
}

/// 環境変数 `variable` のフォルダーの中の `path`。
pub fn under(variable: &str, path: &str) -> Option<PathBuf> {
    Some(PathBuf::from(env::var_os(variable)?).join(path))
}

/// `command` を、画面を出さずに、標準入力と標準出力をつないで起動する。
pub fn talk(command: &mut Command) -> io::Result<Child> {
    command
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
}

/// `child` と、それが起動したもの全部を止める。
///
/// `.cmd` を通すと、間に `cmd.exe` が入る。`child` だけを止めても、中身が残る。
pub fn kill_tree(child: &mut Child) -> io::Result<()> {
    Command::new("taskkill")
        .args(["/t", "/f", "/pid", &child.id().to_string()])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    child.wait()?;
    Ok(())
}

/// `command` を動かし、標準出力を返す。失敗で終わったら `Err`。
///
/// 標準エラーには、利用者の題名やパスが入ることがある。`Err` には入れない。
pub fn read(mut command: Command) -> io::Result<String> {
    let mut child = command
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    // 出力が多いと、読むまで終わらない。
    let (sender, output) = mpsc::channel();
    let stdout = child.stdout.take();
    thread::spawn(move || {
        let mut text = String::new();
        let read = stdout.map_or(Ok(0), |mut stdout| stdout.read_to_string(&mut text));
        // 失敗するのは、待つのをやめたあとだけ。
        let _ = sender.send(read.map(|_| text));
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait()? {
            Some(status) => break status,
            None if started.elapsed() > LIMIT => {
                // コマンドが起動したものまでは止めない。製品の本体を起動していたら、巻き込む。
                child.kill()?;
                child.wait()?;
                return Err(ErrorKind::TimedOut.into());
            }
            None => thread::sleep(Duration::from_millis(20)),
        }
    };
    // コマンドが起動した別のプロセスが、出力を持ったままのことがある。
    let text = output
        .recv_timeout(Duration::from_secs(2))
        .map_err(|_| io::Error::from(ErrorKind::TimedOut))??;
    match status.success() {
        true => Ok(text),
        false => Err(io::Error::other(format!("{status}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_found_in_the_path_or_at_the_given_place() {
        let cmd = find("cmd", []).unwrap();
        assert!(cmd.ends_with("cmd.exe"), "{cmd:?}");
        assert_eq!(find("skimado-no-such-command", []), None);
        let others = [PathBuf::from(r"C:\no-such-file.exe"), cmd.clone()];
        assert_eq!(find("skimado-no-such-command", others), Some(cmd));
    }

    #[test]
    fn long_output_is_read_and_a_failure_does_not_tell_what_was_said() {
        let run = |script: &str| {
            let mut command = Command::new("cmd");
            command.args(["/d", "/c", script]);
            read(command)
        };
        let text = run("for /l %i in (1,1,3000) do @echo 0123456789012345678901234567890").unwrap();
        assert_eq!(text.lines().count(), 3000);
        let error = run("echo secret-out & echo secret-err 1>&2 & exit 3").unwrap_err();
        let error = error.to_string();
        assert!(error.contains('3') && !error.contains("secret"), "{error}");
    }
}
