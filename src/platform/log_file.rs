//! ログをファイルに書く。debug ビルドでは stderr にも出す。

use std::{
    env,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

use env_logger::{Builder, Env, Target};
use windows::Win32::System::SystemInformation::GetLocalTime;

/// `name` の名前のファイルに、ログを書き始める。書けなければ、stderr だけに出す。
///
/// 動いている Skimado のログを動かさないように、二重起動の確認のあとで呼ぶ。
pub fn init(name: &str) {
    let mut builder = Builder::from_env(Env::default().default_filter_or("warn,skimado=info"));
    builder.format(|buffer, record| {
        // SAFETY: 引数のない関数で、今の時刻を値で返す。
        let now = unsafe { GetLocalTime() };
        writeln!(
            buffer,
            "{}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} {:<5} {}: {}",
            now.wYear,
            now.wMonth,
            now.wDay,
            now.wHour,
            now.wMinute,
            now.wSecond,
            now.wMilliseconds,
            record.level(),
            record.target(),
            record.args()
        )
    });
    let file = directory()
        .ok_or_else(|| io::ErrorKind::NotFound.into())
        .and_then(|dir| open(&dir, name));
    let error = match file {
        Ok(file) => {
            builder.target(Target::Pipe(Box::new(Output(file))));
            None
        }
        Err(error) => Some(error),
    };
    builder.init();
    if let Some(error) = error {
        log::warn!("ログをファイルに書けません: {error}");
    }
}

fn directory() -> Option<PathBuf> {
    Some(PathBuf::from(env::var_os("LOCALAPPDATA")?).join("Skimado"))
}

/// 前回のログを `<name>.old.log` に移し、新しい `<name>.log` を開く。
fn open(dir: &Path, name: &str) -> io::Result<File> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("{name}.log"));
    // 初めての起動では、移すものがない。移せなかったときは、前回のログに書き足す。
    let _ = fs::rename(&path, dir.join(format!("{name}.old.log")));
    File::options().create(true).append(true).open(path)
}

struct Output(File);

impl Write for Output {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if cfg!(debug_assertions) {
            // 端末がなくても、ファイルには書く。
            let _ = io::stderr().write_all(buffer);
        }
        self.0.write_all(buffer)?;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    #[test]
    fn each_start_keeps_only_the_log_of_the_previous_one() {
        let dir = TestDir::new("log");
        let dir = dir.path().join("Skimado");
        for run in ["1回目", "2回目", "3回目"] {
            let mut log = open(&dir, "skimado").unwrap();
            log.write_all(run.as_bytes()).unwrap();
        }
        let read = |name| fs::read_to_string(dir.join(name)).unwrap();
        assert_eq!(read("skimado.log"), "3回目");
        assert_eq!(read("skimado.old.log"), "2回目");
    }
}
