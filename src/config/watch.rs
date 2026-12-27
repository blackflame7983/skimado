//! 設定ファイルを読み、保存されたら読み直す。

use std::{
    env,
    ffi::OsStr,
    fs::{self, File},
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::Duration,
};

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher as _};

use super::{Config, ConfigError, create_if_missing, parse};

/// 最後の通知から、読むまでの時間。1回の保存でも、通知はいくつかに分かれて届く。
const SETTLE: Duration = Duration::from_millis(250);

/// 読んでから、その間の書き込みの通知を待つ時間。
const CONFIRM: Duration = Duration::from_millis(30);

/// 読めないときに、やり直す回数と間隔。置き換えの途中と、ほかのアプリが開いている間がある。
const RETRIES: u32 = 10;
const RETRY_DELAY: Duration = Duration::from_millis(50);

/// 設定ファイルと、最後に読んだ中身。
pub struct ConfigFile {
    path: PathBuf,
    /// まだ読めていないか、最後に読めなかったら `None`。
    text: Option<String>,
}

impl ConfigFile {
    pub fn new(path: PathBuf) -> Self {
        Self { path, text: None }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 設定ファイルを読む。なければ、例を書き出して、それを読む。
    pub fn load_or_create(&mut self) -> Result<Config, ConfigError> {
        create_if_missing(&self.path)?;
        self.parse(read(&self.path))
    }

    /// すぐに1回と、ファイルが変わるたびに読み、中身が前と違えば `on_load` に渡す。
    ///
    /// 見張れないときは、すぐに1回読むだけになる。フォルダーごと消えたあとも、見張りは戻らない。
    pub fn watch(
        self,
        on_load: impl Fn(Result<Config, ConfigError>) + Send + 'static,
    ) -> io::Result<Watch> {
        let (changes, changed) = mpsc::channel();
        let watcher = watch_folder(&self.path, changes.clone())
            .inspect_err(|error| log::error!("設定ファイルを見張れません: {error}"))
            .ok();
        thread::Builder::new()
            .name("config".into())
            .spawn(move || self.follow(&changed, on_load))?;
        Ok(Watch {
            _watcher: watcher,
            _changes: changes,
        })
    }

    fn follow(mut self, changed: &Receiver<()>, on_load: impl Fn(Result<Config, ConfigError>)) {
        loop {
            let text = read(&self.path);
            match changed.recv_timeout(CONFIRM) {
                // 書いている途中の中身を、読んだかもしれない。
                Ok(()) => {}
                Err(RecvTimeoutError::Timeout) => {
                    if self.is_new(&text) {
                        on_load(self.parse(text));
                    }
                    if changed.recv().is_err() {
                        return;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
            while changed.recv_timeout(SETTLE).is_ok() {}
        }
    }

    /// 読んだ結果を、知らせる必要があるか。
    fn is_new(&self, text: &io::Result<String>) -> bool {
        match text {
            Ok(text) => self.text.as_ref() != Some(text),
            Err(error) if error.kind() == io::ErrorKind::NotFound && self.text.is_some() => {
                log::warn!(
                    "設定ファイル {} がなくなったので、戻るまで前の設定で動かします",
                    self.path.display()
                );
                false
            }
            Err(_) => true,
        }
    }

    fn parse(&mut self, text: io::Result<String>) -> Result<Config, ConfigError> {
        self.text = text.as_ref().ok().cloned();
        let text = text.map_err(|error| {
            ConfigError::new(format!(
                "設定ファイル {} を読めません: {error}",
                self.path.display()
            ))
        })?;
        parse(&text, folder(&self.path))
    }
}

/// 設定ファイルの見張り。破棄すると、止まる。
pub struct Watch {
    _watcher: Option<RecommendedWatcher>,
    /// 見張れないときも、読むスレッドを、破棄するまで待たせておく。
    _changes: Sender<()>,
}

/// 設定ファイルが変わったかもしれないたびに、`changes` に送る。
///
/// ファイルを見張ると、名前を変えて置き換える保存で、見張る相手がいなくなる。
fn watch_folder(path: &Path, changes: Sender<()>) -> notify::Result<RecommendedWatcher> {
    let name = |path: &Path| path.file_name().map(OsStr::to_ascii_lowercase);
    let config = name(path);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        let is_config = match event {
            // 通知があふれると、どのファイルのことか、わからなくなる。
            Ok(event) => {
                event.paths.is_empty() || event.paths.iter().any(|path| name(path) == config)
            }
            Err(error) => {
                log::warn!("設定ファイルの見張りに失敗しました: {error}");
                true
            }
        };
        if is_config {
            // 受け手がなくなるのは、見張りをやめたときだけ。
            let _ = changes.send(());
        }
    })?;
    watcher.watch(folder(path), RecursiveMode::NonRecursive)?;
    Ok(watcher)
}

pub fn folder(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

/// 中身の違いに気づくための番号。FNV-1a。中身を守るものではない。
pub fn fingerprint(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// 設定ファイル `path` を読んで書き終わるまでの `act` を、ほかのプロセスの `act` と重ならないようにする。
///
/// ドック、設定画面、AI の数だけある MCP のサーバーが、同じファイルを書く。
pub fn exclusively<T>(path: &Path, act: impl FnOnce() -> T) -> T {
    let name = fingerprint(&path.to_string_lossy().to_lowercase());
    // 設定のフォルダーは、利用者が開くこともあるので、散らかさない。
    let lock = env::temp_dir().join(format!("skimado-{name:016x}.lock"));
    let held = File::create(lock).and_then(|file| file.lock().map(|()| file));
    if let Err(error) = &held {
        // 書けなくなるよりは、よい。
        log::warn!("ほかのプロセスの書き込みを待てません: {error}");
    }
    act()
}

pub fn read(path: &Path) -> io::Result<String> {
    retry(|| fs::read_to_string(path))
}

/// `path` の中身を `text` にする。
///
/// 途中までの中身をほかのプロセスが読まないように、隣に書いてから、名前を変えて置き換える。
pub fn replace(path: &Path, text: &str) -> io::Result<()> {
    let mut new = path.to_owned().into_os_string();
    new.push(".tmp");
    let put = || {
        let mut file = File::create(&new)?;
        file.write_all(text.as_bytes())?;
        // 名前だけが先に変わると、電源が切れたときに、中身が空になる。
        file.sync_all()?;
        drop(file);
        retry(|| fs::rename(&new, path))
    };
    put().inspect_err(|_| {
        // 作れなかったのなら、ない。
        let _ = fs::remove_file(&new);
    })
}

/// ほかのアプリがファイルを開いている間の失敗なら、少し待って、やり直す。
pub fn retry<T>(action: impl Fn() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..RETRIES {
        match action() {
            // 中身が文字でないなら、やり直しても変わらない。
            Err(error) if error.kind() != io::ErrorKind::InvalidData => {
                thread::sleep(RETRY_DELAY);
            }
            done => return done,
        }
    }
    action()
}

#[cfg(test)]
mod tests {
    use std::{
        fs::{File, OpenOptions},
        os::windows::fs::OpenOptionsExt as _,
        time::Instant,
    };

    use super::*;
    use crate::{config::EXAMPLE, test_dir::TestDir};

    /// 見分けられるように、厚さを `thickness` にした設定。
    fn text(thickness: u32) -> String {
        format!("version = 1\n[dock]\nthickness = {thickness}\n[[pages]]\nid = \"main\"\n")
    }

    /// 見張っている設定ファイル。
    struct Watched {
        loads: Receiver<Result<Config, ConfigError>>,
        _watch: Watch,
        path: PathBuf,
        /// 見張りのあとで消えるように、最後に置く。
        dir: TestDir,
    }

    impl Watched {
        /// 厚さが 240 の設定を読み終えて、見張り始める。
        fn new(name: &str) -> Self {
            let dir = TestDir::new(name);
            let path = dir.path().join("config.toml");
            fs::write(&path, text(240)).unwrap();
            let mut file = ConfigFile::new(path.clone());
            file.load_or_create().unwrap();
            let (send, loads) = mpsc::channel();
            let watch = file
                .watch(move |loaded| send.send(loaded).unwrap())
                .unwrap();
            // 見張り始めてすぐに読むのが終わるまで待つ。
            thread::sleep(CONFIRM * 3);
            Self {
                loads,
                _watch: watch,
                path,
                dir,
            }
        }

        /// 落ち着くまでに届いた、設定の厚さと誤りの文。
        fn loaded(&self) -> Vec<Result<u32, String>> {
            let mut loads = Vec::new();
            while let Ok(loaded) = self.loads.recv_timeout(SETTLE * 3) {
                loads.push(match loaded {
                    Ok(config) => Ok(config.dock.thickness),
                    Err(error) => Err(error.to_string()),
                });
            }
            loads
        }

        /// 隣に書いてから、設定ファイルの名前に変える。
        fn replace(&self, text: &str) {
            let new = self.dir.path().join("config.toml.tmp");
            fs::write(&new, text).unwrap();
            fs::rename(&new, &self.path).unwrap();
        }
    }

    #[test]
    fn overwritten_file_is_read_once() {
        let file = Watched::new("watch-overwrite");
        assert_eq!(file.loaded(), [], "見張り始めたとき");
        fs::write(&file.path, text(300)).unwrap();
        assert_eq!(file.loaded(), [Ok(300)]);
    }

    #[test]
    fn replaced_file_is_read_once() {
        let file = Watched::new("watch-replace");
        for thickness in [300, 301] {
            file.replace(&text(thickness));
            assert_eq!(file.loaded(), [Ok(thickness)]);
        }
    }

    #[test]
    fn file_deleted_before_it_is_replaced_never_becomes_the_example() {
        let file = Watched::new("watch-delete");
        for (wait, thickness) in [(Duration::ZERO, 300), (SETTLE * 2, 301)] {
            fs::remove_file(&file.path).unwrap();
            let start = Instant::now();
            while start.elapsed() < wait {
                assert!(!file.path.exists(), "例が書き出された");
                thread::sleep(Duration::from_millis(1));
            }
            file.replace(&text(thickness));
            assert_eq!(file.loaded(), [Ok(thickness)], "{wait:?}");
            assert_ne!(fs::read_to_string(&file.path).unwrap(), EXAMPLE);
        }
    }

    #[test]
    fn only_the_last_of_many_quick_saves_is_read() {
        let file = Watched::new("watch-many");
        for thickness in 300..320 {
            fs::write(&file.path, text(thickness)).unwrap();
            thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(file.loaded(), [Ok(319)]);
    }

    /// エディターによっては、空にしてから書くまでに間がある。
    #[test]
    fn half_written_file_is_not_reported_as_a_mistake() {
        let file = Watched::new("watch-half");
        File::create(&file.path).unwrap();
        thread::sleep(SETTLE / 2);
        fs::write(&file.path, text(300)).unwrap();
        assert_eq!(file.loaded(), [Ok(300)]);
    }

    #[test]
    fn file_locked_by_another_app_is_read_when_it_is_released() {
        let file = Watched::new("watch-locked");
        fs::write(&file.path, text(300)).unwrap();
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file.path)
            .unwrap();
        thread::sleep(SETTLE + RETRY_DELAY * 3);
        drop(lock);
        assert_eq!(file.loaded(), [Ok(300)]);
    }

    #[test]
    fn missing_file_keeps_the_last_config_until_it_comes_back() {
        let file = Watched::new("watch-missing");
        fs::remove_file(&file.path).unwrap();
        assert_eq!(file.loaded(), []);
        assert!(!file.path.exists(), "例が書き出された");
        file.replace(&text(240));
        assert_eq!(file.loaded(), [], "前と同じ中身");
        file.replace(&text(300));
        assert_eq!(file.loaded(), [Ok(300)]);
    }

    #[test]
    fn same_contents_and_other_files_are_ignored() {
        let file = Watched::new("watch-same");
        fs::write(&file.path, text(240)).unwrap();
        fs::write(file.dir.path().join("other.toml"), "version = 2").unwrap();
        assert_eq!(file.loaded(), []);
    }

    #[test]
    fn mistake_is_reported_and_then_the_corrected_file() {
        let file = Watched::new("watch-mistake");
        fs::write(&file.path, text(1)).unwrap();
        let [Err(error)] = &file.loaded()[..] else {
            panic!("誤りが1回だけ届くはず");
        };
        assert!(error.starts_with("設定ファイルの 3 行目"), "{error}");
        fs::write(&file.path, text(240)).unwrap();
        assert_eq!(file.loaded(), [Ok(240)]);
    }

    #[test]
    fn file_is_read_once_even_if_its_folder_cannot_be_watched() {
        let dir = TestDir::new("watch-no-folder");
        let path = dir.path().join("none").join("config.toml");
        let (send, loads) = mpsc::channel();
        let watch = ConfigFile::new(path)
            .watch(move |loaded| send.send(loaded).unwrap())
            .unwrap();
        let loaded = loads.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(loaded.unwrap_err().to_string().contains("読めません"));
        drop(watch);
        let ended = loads.recv_timeout(Duration::from_secs(5));
        assert_eq!(ended, Err(RecvTimeoutError::Disconnected));
    }
}
