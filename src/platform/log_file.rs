//! ログをファイルに書く。debug ビルドでは stderr にも出す。

use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

use env_logger::{Builder, Env, Target};
use log::LevelFilter;
use windows::Win32::System::SystemInformation::GetLocalTime;

use super::package;

/// 1つのファイルに書く量の上限。何週間も動かしたまま、同じ誤りが続いても、増え続けないようにする。
const LIMIT: usize = 1024 * 1024;

/// `RUST_LOG` がないときに書くもの。
const FILTER: &str = "warn,skimado=info";

/// `RUST_LOG` があっても、書かないもの。
///
/// SVG を読む部品は、利用者の画像の中身を書くことがある。動く SVG では、同じ警告を1コマごとに書くこともある。
const SILENT: [&str; 5] = ["resvg", "simplecss", "svgtypes", "tiny_skia", "usvg"];

fn silence(builder: &mut Builder) {
    for part in SILENT {
        builder.filter_module(part, LevelFilter::Off);
    }
}

/// `name` の名前のファイルに、ログを書き始める。書けなければ、stderr だけに出す。
///
/// 動いている Skimado のログを動かさないように、二重起動の確認のあとで呼ぶ。
pub fn init(name: &str) {
    let mut builder = Builder::from_env(Env::default().default_filter_or(FILTER));
    silence(&mut builder);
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
    let file = package::records_dir()
        .ok_or_else(|| io::ErrorKind::NotFound.into())
        .and_then(|dir| Output::open(&dir, name, LIMIT));
    let error = match file {
        Ok(output) => {
            builder.target(Target::Pipe(Box::new(output)));
            None
        }
        Err(error) => Some(error),
    };
    builder.init();
    if let Some(error) = error {
        log::warn!("ログをファイルに書けません: {error}");
    }
}

/// 今までのログを `<name>.old.log` に移し、新しい `<name>.log` を開く。
fn open(dir: &Path, name: &str) -> io::Result<File> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("{name}.log"));
    // 初めての起動では、移すものがない。移せなかったときは、今までのログに書き足す。
    let _ = fs::rename(&path, dir.join(format!("{name}.old.log")));
    File::options().create(true).append(true).open(path)
}

struct Output {
    file: File,
    dir: PathBuf,
    name: String,
    limit: usize,
    /// 最後に移そうとしてから書いた量。
    written: usize,
}

impl Output {
    fn open(dir: &Path, name: &str, limit: usize) -> io::Result<Self> {
        Ok(Self {
            file: open(dir, name)?,
            dir: dir.to_owned(),
            name: name.to_owned(),
            limit,
            written: 0,
        })
    }
}

impl Write for Output {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if cfg!(debug_assertions) {
            // 端末がなくても、ファイルには書く。
            let _ = io::stderr().write_all(buffer);
        }
        // `env_logger` は1件ずつまとめて渡すので、1件が2つのファイルに分かれない。
        if self.written > 0 && self.written + buffer.len() > self.limit {
            // 移せなければ、今のファイルに書き続け、また上限まで書いたら試す。
            self.written = 0;
            if let Ok(file) = open(&self.dir, &self.name) {
                self.file = file;
            }
        }
        self.file.write_all(buffer)?;
        self.written += buffer.len();
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    #[test]
    fn contents_of_pictures_stay_out_even_when_everything_is_asked_for() {
        let mut builder = Builder::new();
        builder.parse_filters("trace,usvg=debug");
        silence(&mut builder);
        let logger = builder.build();
        let is_written = |target: &str| {
            let about = log::Metadata::builder()
                .level(log::Level::Error)
                .target(target)
                .build();
            log::Log::enabled(&logger, &about)
        };
        assert!(is_written("skimado::app"));
        for part in SILENT {
            assert!(
                !is_written(part) && !is_written(&format!("{part}::parser")),
                "{part}"
            );
        }
    }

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

    #[test]
    fn a_full_log_is_moved_and_writing_goes_on_in_a_new_one() {
        let dir = TestDir::new("log-full");
        let mut log = Output::open(dir.path(), "skimado", 10).unwrap();
        for line in ["aaaa\n", "bbbb\n", "cccc\n", "dddd\n", "eeee\n"] {
            log.write_all(line.as_bytes()).unwrap();
        }
        let read = |name| fs::read_to_string(dir.path().join(name)).unwrap();
        assert_eq!(read("skimado.log"), "eeee\n");
        assert_eq!(read("skimado.old.log"), "cccc\ndddd\n");
    }

    #[test]
    fn a_log_that_cannot_be_moved_is_still_written() {
        let dir = TestDir::new("log-stuck");
        // 同じ名前のフォルダーがあると、移せない。
        let old = dir.path().join("skimado.old.log");
        fs::create_dir_all(old.join("中身")).unwrap();
        let mut log = Output::open(dir.path(), "skimado", 10).unwrap();
        let lines = ["aaaa\n", "bbbb\n", "cccc\n", "dddd\n"];
        for line in lines {
            log.write_all(line.as_bytes()).unwrap();
        }
        let path = dir.path().join("skimado.log");
        assert_eq!(fs::read_to_string(&path).unwrap(), lines.concat());

        // 移せるようになれば、次に上限まで書いたときに移る。
        fs::remove_dir_all(&old).unwrap();
        log.write_all(b"eeee\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "eeee\n");
        assert_eq!(fs::read_to_string(&old).unwrap(), lines.concat());
    }
}
