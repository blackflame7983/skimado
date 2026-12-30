//! 名前を付けて取っておくテーマ。設定ファイルの隣の `themes` に、1つずつファイルにする。
//!
//! ドックは読まない。選んだときに、設定画面が `[look]` に書き写す。

use crate::text;

use std::{
    fmt::Write as _,
    fs, io,
    path::{Display, Path, PathBuf},
};

use toml_edit::Value;

use super::{
    ConfigError, Look, is_plain_line,
    look::{self, Colors, IconStyle, Paint},
    parse::Source,
    schema,
    watch::{folder, replace},
};

/// テーマのファイルの、大きさの上限。ほかのファイルを選んだときに、全部は読まない。
const MOST: u64 = 64 * 1024;
/// お気に入りの一覧。1行に1つ、`SavedTheme::key` か `Colors::key` を書く。
///
/// テーマのファイルには書かない。人に渡したときに、付いていってしまう。
const FAVORITES: &str = "favorites.txt";
/// 名前の長さの上限。
const NAME: usize = 40;

#[derive(Debug, Clone, PartialEq)]
pub struct SavedTheme {
    pub name: String,
    pub path: PathBuf,
    /// `smooth` は、テーマに入らない。いつも既定の値。
    pub look: Look,
}

/// テーマを置くフォルダー。まだないこともある。
pub struct ThemeFolder(PathBuf);

impl ThemeFolder {
    /// 設定ファイル `config` の隣。
    pub fn of(config: &Path) -> Self {
        Self(folder(config).join("themes"))
    }

    /// 名前の順に並べたテーマと、読めなかったファイルの誤り。
    pub fn list(&self) -> (Vec<SavedTheme>, Vec<ConfigError>) {
        let (mut themes, mut broken) = (Vec::new(), Vec::new());
        for entry in fs::read_dir(&self.0).into_iter().flatten().flatten() {
            let path = entry.path();
            let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
            if is_file && path.extension().is_some_and(|kind| kind == "toml") {
                match open(&path) {
                    Ok(theme) => themes.push(theme),
                    Err(error) => broken.push(error),
                }
            }
        }
        themes.sort_by(|a, b| (&a.name, &a.path).cmp(&(&b.name, &b.path)));
        (themes, broken)
    }

    /// `look` を `name` で取っておき、そのファイルを返す。同じ名前のものがあれば、置き換える。
    pub fn save(&self, name: &str, look: &Look) -> Result<PathBuf, ConfigError> {
        let name = checked(name)?;
        let (themes, _) = self.list();
        let same = themes.into_iter().find(|theme| theme.name == name);
        let path = same.map_or_else(|| self.free_path(name), |theme| theme.path);
        let put = || {
            fs::create_dir_all(&self.0)?;
            replace(&path, &text(name, look))
        };
        put().map_err(|error| failure(&path, text::theme_file::write_failed, &error))?;
        Ok(path)
    }

    /// `theme` の名前を `name` に変え、そのファイルを返す。ファイルの名前も合わせる。
    pub fn rename(&self, theme: &SavedTheme, name: &str) -> Result<PathBuf, ConfigError> {
        let name = checked(name)?;
        let (themes, _) = self.list();
        let is_taken = |held: &SavedTheme| held.name == name && held.path != theme.path;
        if themes.iter().any(is_taken) {
            return Err(ConfigError::new(text::theme_file::name_taken()));
        }
        let wanted = self.0.join(format!("{}.toml", file_stem(name)));
        // 大文字と小文字だけを変えたときは、同じファイルになる。
        let is_same = fs::canonicalize(&wanted).ok() == fs::canonicalize(&theme.path).ok();
        let path = match is_same && theme.path.exists() {
            true => theme.path.clone(),
            false => self.free_path(name),
        };
        replace(&path, &text(name, &theme.look))
            .map_err(|error| failure(&path, text::theme_file::write_failed, &error))?;
        if path != theme.path {
            theme.remove()?;
            let (old, new) = (theme.key(), key(&path));
            self.keep_favorites(|favorites| {
                for favorite in favorites.iter_mut().filter(|favorite| **favorite == old) {
                    favorite.clone_from(&new);
                }
            });
        }
        Ok(path)
    }

    /// `theme` を消す。お気に入りからも外す。
    pub fn remove(&self, theme: &SavedTheme) -> Result<(), ConfigError> {
        theme.remove()?;
        let gone = theme.key();
        self.keep_favorites(|favorites| favorites.retain(|favorite| *favorite != gone));
        Ok(())
    }

    /// お気に入りにした順の、テーマの `key`。
    pub fn favorites(&self) -> Result<Vec<String>, ConfigError> {
        let path = self.0.join(FAVORITES);
        match fs::read_to_string(&path) {
            Ok(text) => Ok(text.lines().map(str::to_owned).collect()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(failure(&path, text::theme_file::read_failed, &error)),
        }
    }

    /// `key` のテーマを、お気に入りにするか、外す。新しいお気に入りを返す。
    pub fn toggle_favorite(&self, key: &str) -> Result<Vec<String>, ConfigError> {
        self.edit_favorites(|favorites| {
            match favorites.iter().position(|favorite| favorite == key) {
                Some(index) => drop(favorites.remove(index)),
                None => favorites.push(key.to_owned()),
            }
        })
    }

    fn edit_favorites(
        &self,
        edit: impl FnOnce(&mut Vec<String>),
    ) -> Result<Vec<String>, ConfigError> {
        let old = self.favorites()?;
        let mut favorites = old.clone();
        edit(&mut favorites);
        if favorites == old {
            return Ok(old);
        }
        // ほかのアプリで消したファイルのもの。同じ名前で作り直したときに、勝手に付かないようにする。
        favorites.retain(|key| {
            Colors::ALL.iter().any(|colors| colors.key() == key) || self.0.join(key).exists()
        });
        let path = self.0.join(FAVORITES);
        let text: String = favorites.iter().map(|key| format!("{key}\n")).collect();
        fs::create_dir_all(&self.0)
            .and_then(|()| replace(&path, &text))
            .map_err(|error| failure(&path, text::theme_file::write_failed, &error))?;
        Ok(favorites)
    }

    /// テーマのファイルに合わせて、お気に入りを直す。テーマのほうはもう変えたので、失敗しても続ける。
    fn keep_favorites(&self, edit: impl FnOnce(&mut Vec<String>)) {
        if let Err(error) = self.edit_favorites(edit) {
            log::warn!("テーマのお気に入りを直せません: {error}");
        }
    }

    /// よその場所の `file` を、取っておくものに足す。同じ名前の別のテーマは、置き換えない。
    pub fn import(&self, file: &Path) -> Result<SavedTheme, ConfigError> {
        let theme = open(file)?;
        let (themes, _) = self.list();
        let mut name = theme.name.clone();
        let mut count = 1;
        while let Some(held) = themes.iter().find(|held| held.name == name) {
            if held.look == theme.look {
                return Ok(held.clone());
            }
            count += 1;
            // 番号を付けても、長さの上限に収める。
            let number = format!(" {count}");
            let kept = NAME - number.chars().count();
            let head: String = theme.name.chars().take(kept).collect();
            name = head.trim_end().to_owned() + &number;
        }
        let path = self.save(&name, &theme.look)?;
        Ok(SavedTheme {
            name,
            path,
            ..theme
        })
    }

    /// `name` を付けたファイルの、まだ使っていない場所。
    fn free_path(&self, name: &str) -> PathBuf {
        let stem = file_stem(name);
        let mut path = self.0.join(format!("{stem}.toml"));
        let mut count = 1;
        // 読めないファイルも、上書きしない。
        while path.exists() {
            count += 1;
            path = self.0.join(format!("{stem} ({count}).toml"));
        }
        path
    }
}

/// お気に入りに書く、ファイル `path` のテーマの名前。
fn key(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

impl SavedTheme {
    /// ほかのテーマと区別する名前。ファイルの名前なので、`Colors::key` とは重ならない。
    pub fn key(&self) -> String {
        key(&self.path)
    }

    /// 選んだときの見た目。`now` は今の見た目で、`max_gap` は、今のドックに置ける間隔の上限。
    pub fn fitted(&self, now: &Look, max_gap: u32) -> Look {
        Look {
            gap: self.look.gap.min(max_gap),
            smooth: now.smooth,
            ..self.look
        }
    }

    /// `themes` のうち、今の見た目 `now` にしているもの。
    ///
    /// 見た目が同じものがいくつもあれば、最後に選んだ `picked`。それもなければ、初めから選べる
    /// テーマを優先して `None` にする。
    pub fn chosen<'a>(
        themes: &'a [Self],
        now: &Look,
        max_gap: u32,
        picked: Option<&Path>,
    ) -> Option<&'a Self> {
        let is_same = |theme: &&Self| theme.fitted(now, max_gap) == *now;
        let mut same = themes.iter().filter(is_same);
        let mut again = same.clone();
        let is_preset = Colors::ALL.iter().any(|colors| now.preset(*colors) == *now);
        same.find(|theme| Some(&*theme.path) == picked)
            .or_else(|| again.next().filter(|_| !is_preset))
    }

    /// ほかの人に渡すファイルを、`path` に書く。
    pub fn export(&self, path: &Path) -> Result<(), ConfigError> {
        replace(path, &text(&self.name, &self.look))
            .map_err(|error| failure(path, text::theme_file::write_failed, &error))
    }

    fn remove(&self) -> Result<(), ConfigError> {
        match fs::remove_file(&self.path) {
            // ほかのアプリが、先に消していた。
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err(failure(&self.path, text::theme_file::delete_failed, &error))
            }
            _ => Ok(()),
        }
    }

    /// ファイルの名前にするときの、もとの名前。
    pub fn file_name(&self) -> String {
        format!("{}.toml", file_stem(&self.name))
    }
}

fn open(path: &Path) -> Result<SavedTheme, ConfigError> {
    let size = fs::metadata(path).map(|data| data.len());
    let text = size.and_then(|size| match size > MOST {
        true => Err(io::Error::other(text::theme_file::too_large())),
        // 画面を止めないように、やり直さない。
        false => fs::read_to_string(path),
    });
    let text = text.map_err(|error| failure(path, text::theme_file::read_failed, &error))?;
    let (name, look) = parse(&text).map_err(|error| {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        ConfigError::new(match error.line {
            Some(line) => text::theme_file::unreadable_line(file, line, error.message()),
            None => text::theme_file::unreadable(file, error.message()),
        })
    })?;
    Ok(SavedTheme {
        name,
        path: path.to_owned(),
        look,
    })
}

fn parse(text: &str) -> Result<(String, Look), ConfigError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let source = Source::new(text, Path::new(""));
    let raw: schema::Theme = toml::from_str(text).map_err(|error| {
        // もらったファイルを選んだ人に、書き方の用語は伝わらない。
        let message = text::theme_file::broken();
        source.error(error.span(), message)
    })?;
    let name = checked(&raw.name)?.to_owned();
    let look = schema::Look {
        colors: raw.colors,
        background: raw.background,
        tile: raw.tile,
        text: raw.text,
        accent: raw.accent,
        font: raw.font,
        icons: raw.icons,
        material: raw.material,
        radius: raw.radius,
        gap: raw.gap,
        smooth: None,
    };
    Ok((name, look::look(source, look)?))
}

fn text(name: &str, look: &Look) -> String {
    let mut text = format!(
        "# {}\nname = {}\ncolors = \"{}\"\n",
        text::theme_file::heading(),
        Value::from(name),
        look.colors.key()
    );
    for paint in Paint::ALL {
        if let Some(color) = look.paint(paint) {
            // `String` には、いつでも書ける。
            let _ = writeln!(text, "{} = \"{color}\"", paint.key());
        }
    }
    if let Some(font) = look.font {
        let _ = writeln!(text, "font = {}", Value::from(font.0));
    }
    if look.material != look.colors.material() {
        let _ = writeln!(text, "material = \"{}\"", look.material.key());
    }
    if look.icons != IconStyle::default() {
        let _ = writeln!(text, "icons = \"{}\"", look.icons.key());
    }
    let _ = writeln!(text, "radius = {}\ngap = {}", look.radius, look.gap);
    text
}

/// 前後の空白を除いた、使える名前。
fn checked(name: &str) -> Result<&str, ConfigError> {
    let name = name.trim();
    match is_plain_line(name, NAME) {
        true => Ok(name),
        false => Err(ConfigError::new(text::theme_file::name_length(NAME))),
    }
}

/// Windows のファイルの名前に使える形にした `name`。
fn file_stem(name: &str) -> String {
    let letter = |letter: char| match letter {
        '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
        _ => letter,
    };
    let stem: String = name.chars().map(letter).collect();
    let stem = stem.trim_end_matches(['.', ' ']);
    let device = stem.split('.').next().unwrap_or_default().trim_end();
    let numbered = |kind: &str| {
        let number = device
            .get(..3)
            .filter(|head| head.eq_ignore_ascii_case(kind));
        number.is_some() && device[3..].chars().count() == 1
    };
    let is_device = ["con", "prn", "aux", "nul"]
        .iter()
        .any(|name| device.eq_ignore_ascii_case(name))
        || numbered("com")
        || numbered("lpt");
    match is_device || stem.is_empty() {
        true => format!("_{stem}"),
        false => stem.to_owned(),
    }
}

fn failure<'a>(
    path: &'a Path,
    explain: fn(Display<'a>, &'a io::Error) -> String,
    error: &'a io::Error,
) -> ConfigError {
    ConfigError::new(explain(path.display(), error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::{FontName, Material, Rgb},
        test_dir::TestDir,
    };

    fn sea() -> Look {
        Look {
            tile: Some(Rgb(0x102030)),
            font: FontName::new("游明朝"),
            icons: IconStyle::Plate,
            material: Material::Glass,
            radius: 20,
            gap: 6,
            ..Look::default().preset(Colors::Navy)
        }
    }

    #[test]
    fn favorites_follow_the_files_of_the_themes() {
        let dir = TestDir::new("themes-favorites");
        let folder = ThemeFolder::of(&dir.path().join("config.toml"));
        assert_eq!(folder.favorites(), Ok(vec![]), "ファイルがなくてもよい");
        folder.toggle_favorite("night").unwrap();
        folder.save("海", &sea()).unwrap();
        let find = || folder.list().0.remove(0);
        assert_eq!(
            folder.toggle_favorite(&find().key()),
            Ok(vec!["night".into(), "海.toml".into()])
        );
        // 名前を変えても付いていき、テーマとしては読まれない。
        folder.rename(&find(), "山").unwrap();
        assert_eq!(
            folder.favorites(),
            Ok(vec!["night".into(), "山.toml".into()])
        );
        assert_eq!(folder.list().1, vec![]);
        // 消したあとに、同じ名前で作っても付かない。
        folder.remove(&find()).unwrap();
        folder.save("山", &sea()).unwrap();
        assert_eq!(folder.favorites(), Ok(vec!["night".into()]));
        assert_eq!(folder.toggle_favorite("night"), Ok(vec![]));
    }

    #[test]
    fn saved_theme_comes_back() {
        let dir = TestDir::new("themes-save");
        let folder = ThemeFolder::of(&dir.path().join("config.toml"));
        assert!(folder.list().0.is_empty(), "フォルダーがなくてもよい");
        folder.save(" 夜の\"海\" ", &sea()).unwrap();
        folder.save("CON", &Look::default()).unwrap();
        let (themes, broken) = folder.list();
        assert!(broken.is_empty(), "{broken:?}");
        let found: Vec<_> = themes
            .iter()
            .map(|theme| (&*theme.name, theme.look))
            .collect();
        assert_eq!(found, [("CON", Look::default()), ("夜の\"海\"", sea())]);

        // 同じ名前なら、置き換える。
        folder.save("夜の\"海\"", &Look::default()).unwrap();
        assert_eq!(folder.list().0.len(), 2);
        let theme = folder.list().0.remove(1);
        theme.remove().unwrap();
        assert_eq!(folder.list().0.len(), 1);
        theme.remove().expect("もうなくても、消せたことにする");
    }

    #[test]
    fn names_that_share_a_file_name_do_not_overwrite_each_other() {
        let dir = TestDir::new("themes-names");
        let folder = ThemeFolder::of(&dir.path().join("config.toml"));
        folder.save("a/b", &sea()).unwrap();
        folder.save("a?b", &Look::default()).unwrap();
        fs::write(dir.path().join("themes").join("x.toml"), "壊れている").unwrap();
        folder.save("x", &sea()).unwrap();
        let (themes, broken) = folder.list();
        let names: Vec<_> = themes.iter().map(|theme| &*theme.name).collect();
        assert_eq!(names, ["a/b", "a?b", "x"]);
        assert_eq!(broken.len(), 1);
        assert!(broken[0].to_string().contains("x.toml"), "{}", broken[0]);
    }

    #[test]
    fn imported_theme_does_not_replace_another() {
        let dir = TestDir::new("themes-import");
        let folder = ThemeFolder::of(&dir.path().join("config.toml"));
        folder.save("海", &Look::default()).unwrap();
        let given = SavedTheme {
            name: "海".into(),
            path: PathBuf::new(),
            look: sea(),
        };
        let file = dir.path().join("もらった.toml");
        given.export(&file).unwrap();
        assert_eq!(folder.import(&file).unwrap().name, "海 2");
        // もう一度読んでも、増えない。
        assert_eq!(folder.import(&file).unwrap().name, "海 2");
        let themes = folder.list().0;
        assert_eq!(themes.len(), 2);
        assert_eq!(themes[1].look, sea());
        assert_eq!(folder.import(&file).unwrap().path, themes[1].path);
    }

    #[test]
    fn renamed_theme_keeps_its_look_and_leaves_no_old_file() {
        let dir = TestDir::new("themes-rename");
        let folder = ThemeFolder::of(&dir.path().join("config.toml"));
        folder.save("sea", &sea()).unwrap();
        folder.save("海", &Look::default()).unwrap();
        let theme = |name: &str| {
            let mut themes = folder.list().0.into_iter();
            themes.find(|theme| theme.name == name)
        };
        let sea_theme = theme("sea").unwrap();
        assert!(
            folder.rename(&sea_theme, "海").is_err(),
            "ほかのテーマの名前"
        );
        assert!(folder.rename(&sea_theme, " ").is_err());

        for name in ["夜の海", "SEA", "sea", "sea?"] {
            let before = folder.list().0;
            let old = before.iter().find(|theme| theme.look == sea()).unwrap();
            let path = folder.rename(old, name).unwrap();
            let new = theme(name).unwrap();
            assert_eq!((new.look, &new.path), (sea(), &path), "{name}");
            assert_eq!(folder.list().0.len(), 2, "{name}");
        }
        assert_eq!(theme("海").unwrap().look, Look::default());
    }

    #[test]
    fn number_fits_behind_the_longest_name() {
        let dir = TestDir::new("themes-long");
        let folder = ThemeFolder::of(&dir.path().join("config.toml"));
        let name = "長".repeat(NAME);
        folder.save(&name, &Look::default()).unwrap();
        let given = SavedTheme {
            name: name.clone(),
            path: PathBuf::new(),
            look: sea(),
        };
        let file = dir.path().join("もらった.toml");
        given.export(&file).unwrap();
        let imported = folder.import(&file).unwrap().name;
        assert_eq!(imported.chars().count(), NAME);
        assert!(imported.ends_with(" 2"), "{imported}");
    }

    #[test]
    fn chosen_theme_is_the_last_picked_one_among_the_same_looks() {
        let theme = |name: &str, look| SavedTheme {
            name: name.into(),
            path: name.into(),
            look,
        };
        let wide = Look { gap: 24, ..sea() };
        let preset = Look::default().preset(Colors::Forest);
        let themes = [
            theme("a", sea()),
            theme("b", sea()),
            theme("c", wide),
            theme("d", preset),
        ];
        let chosen = |now: &Look, max_gap, picked: Option<&str>| {
            let picked = picked.map(Path::new);
            let chosen = SavedTheme::chosen(&themes, now, max_gap, picked);
            chosen.map(|theme| &*theme.name)
        };
        // 棒の動きは、テーマに入らない。
        let now = Look {
            smooth: false,
            ..sea()
        };
        assert_eq!(chosen(&now, 24, None), Some("a"));
        assert_eq!(chosen(&now, 24, Some("b")), Some("b"));
        assert_eq!(chosen(&now, 24, Some("d")), Some("a"), "選んだあとで変えた");
        // 広い間隔は、置ける所まで狭める。
        assert_eq!(chosen(&now, 6, Some("c")), Some("c"));
        // 初めから選べるものと同じなら、そちらを囲む。
        assert_eq!(chosen(&preset, 24, None), None);
        assert_eq!(chosen(&preset, 24, Some("d")), Some("d"));
        assert_eq!(chosen(&Look::default(), 24, None), None);
    }

    #[test]
    fn other_files_are_refused_with_the_reason() {
        for (text, part) in [
            ("", "テーマのファイルではない"),
            ("name = \"\"", "1 文字から"),
            ("name = \"a\"\nradius = 99", "0 から 24"),
            ("name = \"a\"\nsmooth = true", "2 行目"),
            ("[[pages]]\nid = \"a\"", "テーマのファイルではない"),
        ] {
            let error = parse(text).expect_err(text);
            assert!(error.to_string().contains(part), "{text}: {error}");
        }
        let (name, look) = parse("name = \"a\"\ncolors = \"paper\"").unwrap();
        assert_eq!((&*name, look.radius), ("a", 4));
    }

    #[test]
    fn file_names_are_usable_in_windows() {
        for (name, expected) in [
            ("夜の海", "夜の海"),
            ("a/b:c", "a_b_c"),
            ("最後の点。.", "最後の点。"),
            ("nul", "_nul"),
            ("COM1.x", "_COM1.x"),
            ("common", "common"),
            ("...", "_"),
            ("音楽", "音楽"),
        ] {
            assert_eq!(file_stem(name), expected, "{name}");
        }
    }
}
