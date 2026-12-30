//! 設定画面から、設定ファイルを書き換える。

use crate::text;
use std::{
    fs::{self, File},
    io::{self, Write as _},
    mem,
    path::{Display, Path, PathBuf},
};

use super::{
    Change, Config, ConfigError, create_if_missing, parse, trace,
    watch::{exclusively, folder, read, replace},
};

/// 設定ファイルの今の中身と、元に戻すための履歴。
pub struct Editor {
    path: PathBuf,
    /// 最後に読むか書いた中身。まだ読めていないか、最後に読めなかったら `None`。
    text: Option<String>,
    /// 最後に使えた中身。まだ1度も使えていなければ `None`。
    good: Option<String>,
    /// 書き換える前の中身。新しいものほど後ろ。
    history: Vec<String>,
    /// 元に戻す前の中身。最後に戻したものほど後ろ。
    undone: Vec<String>,
}

impl Editor {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            text: None,
            good: None,
            history: Vec::new(),
            undone: Vec::new(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 設定ファイルを読む。なければ、例を書き出して、それを読む。
    pub fn load_or_create(&mut self) -> Result<Config, ConfigError> {
        create_if_missing(&self.path)?;
        self.load().map(|(config, _)| config)
    }

    /// ほかのアプリが書き換えていれば、読み直す。最後に読むか書いたときのままなら `None`。
    pub fn sync(&mut self) -> Option<Result<Config, ConfigError>> {
        let before = self.text.clone();
        let loaded = self.load();
        (self.text.is_none() || self.text != before).then(|| loaded.map(|(config, _)| config))
    }

    /// `change` を当てて書く。誤りになるなら、書かない。
    pub fn apply(&mut self, change: &Change) -> Result<Config, ConfigError> {
        exclusively(&self.path.clone(), || self.apply_now(change))
    }

    fn apply_now(&mut self, change: &Change) -> Result<Config, ConfigError> {
        // 読んでから変わっていれば、新しい中身に当てる。
        let (before, text) = self.load()?;
        let edited = change.apply(&text)?;
        let config = parse(&edited, folder(&self.path))?;
        if config != before {
            self.write(edited)?;
            self.history.push(text);
            // 新しく変えたら、戻したものの続きではなくなる。
            self.undone.clear();
        }
        Ok(config)
    }

    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }

    /// 最後の `apply` の前に戻す。ほかのアプリが書き換えていれば、戻さずに、今の設定を返す。
    pub fn undo(&mut self) -> Result<Config, ConfigError> {
        exclusively(&self.path.clone(), || self.undo_now())
    }

    fn undo_now(&mut self) -> Result<Config, ConfigError> {
        let (config, now) = self.load()?;
        let Some(text) = self.history.last().cloned() else {
            return Ok(config);
        };
        let config = parse(&text, folder(&self.path))?;
        self.write(text)?;
        self.history.pop();
        self.undone.push(now);
        Ok(config)
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    /// 最後の `undo` の前に戻す。ほかのアプリが書き換えていれば、`undo` と同じように、何もしない。
    pub fn redo(&mut self) -> Result<Config, ConfigError> {
        exclusively(&self.path.clone(), || self.redo_now())
    }

    fn redo_now(&mut self) -> Result<Config, ConfigError> {
        let (config, now) = self.load()?;
        let Some(text) = self.undone.last().cloned() else {
            return Ok(config);
        };
        let config = parse(&text, folder(&self.path))?;
        self.write(text)?;
        self.undone.pop();
        self.history.push(now);
        Ok(config)
    }

    /// 設定ファイルに誤りがあるときに、`recover` で戻せるか。
    pub fn can_recover(&self) -> bool {
        self.good.is_some()
    }

    /// 最後に使えた中身に戻す。今のファイルは、写しを隣に残す。もう直っていれば、戻さずに、今の設定を返す。
    pub fn recover(&mut self) -> Result<Config, ConfigError> {
        exclusively(&self.path.clone(), || self.recover_now())
    }

    fn recover_now(&mut self) -> Result<Config, ConfigError> {
        let (error, text) = match (self.load(), self.good.clone()) {
            (Ok((config, _)), _) => return Ok(config),
            (Err(error), None) => return Err(error),
            (Err(error), Some(text)) => (error, text),
        };
        log::info!("最後に使えた設定に戻します: {error}");
        let config = parse(&text, folder(&self.path))?;
        self.keep_broken()
            .map_err(|error| self.failure(text::config::keep_failed, &error))?;
        self.write(text)?;
        Ok(config)
    }

    /// 今のファイルの写しを、空いている名前で隣に残す。ファイルがなければ、残すものもない。
    fn keep_broken(&self) -> io::Result<()> {
        // 文字として読めないファイルも、そのまま写す。
        let broken = match fs::read(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            broken => broken?,
        };
        let mut names = (1..).map(|count| match count {
            1 => "broken.toml".to_owned(),
            _ => format!("broken-{count}.toml"),
        });
        loop {
            let copy = self.path.with_extension(names.next().unwrap_or_default());
            match File::create_new(&copy) {
                Ok(mut file) => return file.write_all(&broken).and_then(|()| file.sync_all()),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    // 同じ中身の写しは、増やさない。
                    if fs::read(&copy).is_ok_and(|kept| kept == broken) {
                        return Ok(());
                    }
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// 今の設定と、その元の中身。最後に読むか書いたものと違えば、AI が書いた分のほかは、履歴を捨てる。
    fn load(&mut self) -> Result<(Config, String), ConfigError> {
        let text = read(&self.path);
        let before = mem::replace(&mut self.text, text.as_ref().ok().cloned());
        if self.text != before {
            self.undone.clear();
        }
        match &self.text {
            _ if self.text == before => {}
            Some(text) => trace::extend(&mut self.history, before.as_deref(), &self.path, text),
            None => self.history.clear(),
        }
        let text = text.map_err(|error| self.failure(text::config::read_failed, &error))?;
        let config = parse(&text, folder(&self.path))?;
        self.good = Some(text.clone());
        Ok((config, text))
    }

    /// `text` は、読めるとわかっているもの。
    fn write(&mut self, text: String) -> Result<(), ConfigError> {
        replace(&self.path, &text)
            .map_err(|error| self.failure(text::config::rewrite_failed, &error))?;
        self.good = Some(text.clone());
        self.text = Some(text);
        Ok(())
    }

    fn failure<'a>(
        &'a self,
        explain: fn(Display<'a>, &'a io::Error) -> String,
        error: &'a io::Error,
    ) -> ConfigError {
        ConfigError::new(explain(self.path.display(), error))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{
        config::{Colors, EXAMPLE, Look, Paint, arrange::tests::every_edit},
        test_dir::TestDir,
    };

    /// 設定ファイルの例を読み終えた `Editor`。
    struct Opened {
        editor: Editor,
        dir: TestDir,
    }

    impl Opened {
        fn new(name: &str) -> Self {
            let dir = TestDir::new(name);
            let mut editor = Editor::new(dir.path().join("config.toml"));
            editor.load_or_create().unwrap();
            Self { editor, dir }
        }

        fn text(&self) -> String {
            fs::read_to_string(self.editor.path()).unwrap()
        }

        fn write(&self, text: &str) {
            fs::write(self.editor.path(), text).unwrap();
        }
    }

    #[test]
    fn each_change_can_be_undone_in_turn() {
        let mut opened = Opened::new("editor-undo");
        let changes = [
            Change::Gap(8),
            Change::Look(Look::default().preset(Colors::Navy)),
            Change::Hotkey("Ctrl+Alt+D".parse().ok()),
        ];
        let mut texts = vec![opened.text()];
        for change in &changes {
            let config = opened.editor.apply(change).unwrap();
            assert_eq!(parse(&opened.text(), opened.dir.path()), Ok(config));
            texts.push(opened.text());
        }
        texts.pop();
        while let Some(text) = texts.pop() {
            assert!(opened.editor.can_undo());
            let config = opened.editor.undo().unwrap();
            assert_eq!(opened.text(), text);
            assert_eq!(parse(&text, opened.dir.path()), Ok(config));
        }
        assert!(!opened.editor.can_undo());
        opened.editor.undo().unwrap();
        assert_eq!(opened.text(), EXAMPLE);
        let files = fs::read_dir(opened.dir.path()).unwrap().count();
        assert_eq!(files, 1, "一時ファイルが残っている");
    }

    #[test]
    fn undone_changes_can_be_redone_until_something_new() {
        let mut opened = Opened::new("editor-redo");
        let mut texts = vec![opened.text()];
        for gap in [8, 16, 20, 24] {
            opened.editor.apply(&Change::Gap(gap)).unwrap();
            texts.push(opened.text());
        }
        assert!(!opened.editor.can_redo());
        for text in texts.iter().rev().skip(1) {
            opened.editor.undo().unwrap();
            assert_eq!(opened.text(), *text);
        }
        for text in &texts[1..] {
            assert!(opened.editor.can_redo());
            opened.editor.redo().unwrap();
            assert_eq!(opened.text(), *text);
        }
        assert!(!opened.editor.can_redo());

        opened.editor.undo().unwrap();
        // 同じ値を選んでも、変えたことにならない。
        opened.editor.apply(&Change::Gap(20)).unwrap();
        assert!(opened.editor.can_redo());
        opened.editor.apply(&Change::Gap(4)).unwrap();
        assert!(!opened.editor.can_redo());
        assert_eq!(opened.editor.redo().unwrap().look.gap, 4);
    }

    #[test]
    fn redo_never_overwrites_what_another_app_wrote() {
        let mut opened = Opened::new("editor-redo-outside");
        opened.editor.apply(&Change::Gap(8)).unwrap();
        opened.editor.undo().unwrap();
        let other = opened.text().replace("radius = 8", "radius = 20");
        opened.write(&other);
        assert_eq!(opened.editor.redo().unwrap().look.radius, 20);
        assert_eq!(opened.text(), other);
        assert!(!opened.editor.can_redo());
    }

    #[test]
    fn every_edit_of_a_page_is_undone_at_once() {
        for (index, (text, change)) in every_edit().into_iter().enumerate() {
            let mut opened = Opened::new(&format!("editor-page-{index}"));
            opened.write(text);
            let before = opened.editor.load_or_create().unwrap();
            opened.editor.apply(&change).unwrap();
            assert_ne!(opened.text(), text, "{change:?}");
            assert_eq!(opened.editor.sync(), None, "{change:?}");
            assert_eq!(opened.editor.undo(), Ok(before), "{change:?}");
            assert_eq!(opened.text(), text, "{change:?}");
            assert!(!opened.editor.can_undo(), "{change:?}");
        }
    }

    #[test]
    fn choosing_the_current_value_is_not_a_change() {
        let mut opened = Opened::new("editor-same");
        opened.editor.apply(&Change::Gap(12)).unwrap();
        opened
            .editor
            .apply(&Change::Color(Paint::Accent, None))
            .unwrap();
        assert!(!opened.editor.can_undo());
        assert_eq!(opened.text(), EXAMPLE);
    }

    #[test]
    fn change_is_merged_into_what_another_app_wrote() {
        let mut opened = Opened::new("editor-merge");
        opened.editor.apply(&Change::Gap(8)).unwrap();
        opened.write(&opened.text().replace("radius = 8", "radius = 20 # 自分で"));
        let config = opened.editor.apply(&Change::Gap(16)).unwrap();
        assert_eq!((config.look.gap, config.look.radius), (16, 20));
        assert!(opened.text().contains("radius = 20 # 自分で"));

        opened.editor.undo().unwrap();
        let config = opened.editor.undo().unwrap();
        assert_eq!((config.look.gap, config.look.radius), (8, 20));
    }

    #[test]
    fn undo_never_overwrites_what_another_app_wrote() {
        let mut opened = Opened::new("editor-outside");
        opened.editor.apply(&Change::Gap(8)).unwrap();
        let other = opened.text().replace("radius = 8", "radius = 20");
        opened.write(&other);
        let config = opened.editor.undo().unwrap();
        assert_eq!(config.look.radius, 20);
        assert_eq!(opened.text(), other);
        assert!(!opened.editor.can_undo());
    }

    #[test]
    fn what_the_ai_wrote_is_undone_like_the_own_changes() {
        let mut opened = Opened::new("editor-ai");
        opened.editor.apply(&Change::Gap(8)).unwrap();
        let own = opened.text();
        let by_ai = own.replace("radius = 8", "radius = 20");
        trace::rewrite(opened.editor.path(), &own, &by_ai, trace::Touched::Look).unwrap();
        assert!(matches!(opened.editor.sync(), Some(Ok(_))));
        opened.editor.undo().unwrap();
        assert_eq!(opened.text(), own);
        opened.editor.undo().unwrap();
        assert_eq!(opened.text(), EXAMPLE, "その前の、自分の変更も");
        assert!(!opened.editor.can_undo());
    }

    #[test]
    fn only_what_another_app_wrote_is_synced() {
        let mut opened = Opened::new("editor-sync");
        assert_eq!(opened.editor.sync(), None);
        opened.editor.apply(&Change::Gap(8)).unwrap();
        assert_eq!(opened.editor.sync(), None);
        assert!(opened.editor.can_undo());

        opened.write("version = 1\n[dock]\nthickness = 10\n[[pages]]\nid = \"main\"");
        assert!(matches!(opened.editor.sync(), Some(Err(_))));
        assert!(!opened.editor.can_undo());
        opened.write(EXAMPLE);
        assert!(matches!(opened.editor.sync(), Some(Ok(_))));
    }

    #[test]
    fn broken_file_goes_back_to_the_last_usable_text() {
        let mut opened = Opened::new("editor-recover");
        let good = format!("\u{feff}{}", EXAMPLE.replace('\n', "\r\n"));
        opened.write(&good);
        assert!(matches!(opened.editor.sync(), Some(Ok(_))));
        let copy = |name: &str| fs::read(opened.dir.path().join(name)).ok();
        // 文字として読めないものも、そのまま残す。
        let broken: [&[u8]; 3] = [b"version = 1\n[dock", b"\xff\xfe", b"version = 1\n[dock"];
        for broken in broken {
            fs::write(opened.editor.path(), broken).unwrap();
            assert!(matches!(opened.editor.sync(), Some(Err(_))));
            assert!(opened.editor.can_recover());
            opened.editor.recover().unwrap();
            assert_eq!(opened.text(), good, "1バイトも違わない");
            assert_eq!(opened.editor.sync(), None);
        }
        assert_eq!(copy("config.broken.toml").unwrap(), broken[0]);
        assert_eq!(copy("config.broken-2.toml").unwrap(), broken[1]);
        assert_eq!(copy("config.broken-3.toml"), None, "同じ中身は、増やさない");
    }

    #[test]
    fn lost_file_comes_back_and_a_mended_one_is_kept() {
        let mut opened = Opened::new("editor-mended");
        opened.editor.apply(&Change::Gap(8)).unwrap();
        let good = opened.text();
        fs::remove_file(opened.editor.path()).unwrap();
        assert!(matches!(opened.editor.sync(), Some(Err(_))));
        opened.editor.recover().unwrap();
        assert_eq!(opened.text(), good);

        opened.write("version = 1");
        assert!(matches!(opened.editor.sync(), Some(Err(_))));
        let mended = good.replace("gap = 8", "gap = 16");
        opened.write(&mended);
        assert_eq!(opened.editor.recover().unwrap().look.gap, 16);
        assert_eq!(opened.text(), mended);
        let files = fs::read_dir(opened.dir.path()).unwrap().count();
        assert_eq!(files, 1, "写しは要らない");
    }

    #[test]
    fn file_broken_from_the_start_has_nothing_to_go_back_to() {
        let dir = TestDir::new("editor-never-read");
        let path = dir.path().join("config.toml");
        fs::write(&path, "version = 1").unwrap();
        let mut editor = Editor::new(path.clone());
        assert!(editor.load_or_create().is_err());
        assert!(!editor.can_recover());
        assert!(editor.recover().is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "version = 1");
    }

    #[test]
    fn rejected_change_leaves_the_file_and_tells_why() {
        let mut opened = Opened::new("editor-rejected");
        for (change, part) in [
            (Change::Thickness(171), "thickness を 172 以上"),
            (Change::Hotkey("M".parse().ok()), "「M」"),
            (Change::Radius(25), "0 から 24 まで"),
        ] {
            let error = opened.editor.apply(&change).unwrap_err();
            assert!(error.message().contains(part), "{error}");
        }
        assert_eq!(opened.text(), EXAMPLE);
        assert!(!opened.editor.can_undo());
    }

    #[test]
    fn file_that_cannot_be_replaced_is_left_as_it_is() {
        let mut opened = Opened::new("editor-locked");
        let new = opened.dir.path().join("config.toml.tmp");
        fs::create_dir(&new).unwrap();
        let error = opened.editor.apply(&Change::Gap(8)).unwrap_err();
        assert!(error.message().contains("書き換えられません"), "{error}");
        assert_eq!(opened.text(), EXAMPLE);
        assert!(!opened.editor.can_undo());

        fs::remove_dir(&new).unwrap();
        assert_eq!(opened.editor.apply(&Change::Gap(8)).unwrap().look.gap, 8);
    }
}
