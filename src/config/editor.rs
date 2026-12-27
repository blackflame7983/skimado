//! 設定画面から、設定ファイルを書き換える。

use std::{
    io, mem,
    path::{Path, PathBuf},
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
    /// 書き換える前の中身。新しいものほど後ろ。
    history: Vec<String>,
}

impl Editor {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            text: None,
            history: Vec::new(),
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
        let (config, _) = self.load()?;
        let Some(text) = self.history.last().cloned() else {
            return Ok(config);
        };
        let config = parse(&text, folder(&self.path))?;
        self.write(text)?;
        self.history.pop();
        Ok(config)
    }

    /// 今の設定と、その元の中身。最後に読むか書いたものと違えば、AI が書いた分のほかは、履歴を捨てる。
    fn load(&mut self) -> Result<(Config, String), ConfigError> {
        let text = read(&self.path);
        let before = mem::replace(&mut self.text, text.as_ref().ok().cloned());
        match &self.text {
            _ if self.text == before => {}
            Some(text) => trace::extend(&mut self.history, before.as_deref(), &self.path, text),
            None => self.history.clear(),
        }
        let text = text.map_err(|error| self.failure("読めません", &error))?;
        Ok((parse(&text, folder(&self.path))?, text))
    }

    fn write(&mut self, text: String) -> Result<(), ConfigError> {
        replace(&self.path, &text).map_err(|error| self.failure("書き換えられません", &error))?;
        self.text = Some(text);
        Ok(())
    }

    fn failure(&self, what: &str, error: &io::Error) -> ConfigError {
        ConfigError::new(format!(
            "設定ファイル {} を{what}: {error}",
            self.path.display()
        ))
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
