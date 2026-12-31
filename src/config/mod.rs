//! 設定の型と、設定ファイルの読み込み。GPUI と Win32 に依存しない。

use crate::text::{self, Language};

mod arrange;
mod calendar;
mod change;
mod document;
mod editor;
mod explain;
mod keys;
mod look;
mod parse;
mod picture;
mod place;
mod schema;
mod system;
mod themes;
mod timer;
pub mod trace;
mod usage;
mod watch;

use std::{
    error::Error,
    ffi::OsString,
    fmt,
    fs::{self, File},
    io::{self, Write as _},
    iter,
    path::{self, Path, PathBuf},
    sync::Arc,
};

pub use self::{
    arrange::{Board, Fields, PageChange, PageEdit, Setting, TileEdit},
    calendar::{Calendar, CalendarEdit, ProtectedUrl, color as calendar_color},
    change::Change,
    editor::Editor,
    keys::{Key, KeyChord},
    look::{Colors, FontName, IconStyle, Look, Material, Paint, Rgb, TileColors},
    parse::{glyph, parse, widgets},
    picture::{CENTER, Fit, Picture, is_picture},
    place::{Landing, Line, Place},
    schema::Kind,
    system::Metric,
    themes::{SavedTheme, ThemeFolder},
    usage::Product,
    watch::{ConfigFile, Watch, fingerprint, read},
};

/// 設定ファイルがないときに書き出す例。`example` が、今の言語のものを選ぶ。
pub const EXAMPLE: &str = include_str!("example.toml");
const ENGLISH_EXAMPLE: &str = include_str!("example.en.toml");
const CHINESE_EXAMPLE: &str = include_str!("example.zh-CN.toml");

/// 検証済みの設定。既定は、タイルのないページが1つだけ。
#[derive(Debug, Default, PartialEq)]
pub struct Config {
    /// 省くと、Windows の表示言語に合わせる。
    pub language: Option<Language>,
    pub monitor: MonitorSelector,
    pub dock: DockConfig,
    /// ドックのページ。
    pub pages: Arc<Pages>,
    /// なければ、開くボタンもない。
    pub dashboard: Option<Dashboard>,
    pub swipe: Swipe,
    pub look: Look,
    /// オンにした追加機能。
    pub plugins: Vec<Plugin>,
    /// AI が、MCP で並びを変えられるか。
    pub assistant: bool,
    /// 予定を取ってくるカレンダー。書いた順。
    pub calendars: Arc<Vec<Calendar>>,
}

impl Config {
    /// ドックの予約も、ウィンドウの大きさも、`other` と同じになるか。
    pub fn is_placed_like(&self, other: &Self) -> bool {
        self.monitor == other.monitor
            && self.dock == other.dock
            && self.dashboard.is_some() == other.dashboard.is_some()
    }

    /// どこかのページに、再生中の曲のタイルがあるか。
    pub fn has_media(&self) -> bool {
        let dashboard = self.dashboard.as_ref().map(|dashboard| &dashboard.pages);
        iter::once(&self.pages)
            .chain(dashboard)
            .flat_map(|pages| pages.iter())
            .flat_map(|page| &page.tiles)
            .any(|tile| matches!(tile.widget, Widget::Media { .. }))
    }

    /// `board` のページ。ダッシュボードがなければ `None`。
    pub fn pages_of(&self, board: Board) -> Option<&Arc<Pages>> {
        match board {
            Board::Dock => Some(&self.pages),
            Board::Dashboard => self.dashboard.as_ref().map(|dashboard| &dashboard.pages),
        }
    }

    /// 今の厚さのドックに、`grid` のマスが収まるか。
    pub fn holds(&self, grid: Grid) -> bool {
        grid.depth(self.dock.edge, self.look.gap) <= self.dock.thickness
    }

    /// これより薄いドックには、今のページのマスが収まらない。
    pub fn min_thickness(&self) -> u32 {
        self.depth(self.look.gap)
    }

    /// 今の厚さのドックに、今のページのマスが収まる、最も広い間隔。
    pub fn max_gap(&self) -> u32 {
        Look::GAP
            .rev()
            .find(|&gap| self.depth(gap) <= self.dock.thickness)
            .unwrap_or(*Look::GAP.start())
    }

    /// タイルの間隔が `gap` のとき、どのページのマスも収まる厚さ。
    fn depth(&self, gap: u32) -> u32 {
        self.pages
            .iter()
            .map(|page| page.grid.depth(self.dock.edge, gap))
            .fold(0, u32::max)
    }
}

/// ドックを置くモニターの決め方。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum MonitorSelector {
    /// タッチ対応で、メイン以外のモニター。
    #[default]
    Auto,
    /// メインモニター。名前がなくても選べる。
    Primary,
    /// EDID の表示名が一致するモニター。
    Name(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct DockConfig {
    pub edge: Edge,
    /// 画面の端からの厚さ。論理ピクセル。
    pub thickness: u32,
}

impl Default for DockConfig {
    fn default() -> Self {
        Self {
            edge: Edge::Bottom,
            thickness: 240,
        }
    }
}

/// ドックを付ける画面の辺。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Bottom,
    Top,
    Left,
    Right,
}

impl Edge {
    /// 左右の辺か。ドックは縦長になり、列が厚さの方向に並ぶ。
    pub fn is_vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

/// ドックの外側に広げて見せる画面。
#[derive(Debug, PartialEq)]
pub struct Dashboard {
    pub pages: Arc<Pages>,
    /// 開くか閉じるホットキー。
    pub hotkey: Option<KeyChord>,
    pub animation: Animation,
}

impl Dashboard {
    /// 列がドックとそろい、1920×960 でほぼ正方形になる。
    pub const GRID: Grid = Grid {
        columns: 12,
        rows: 6,
    };
}

/// ダッシュボードの開き方と閉じ方。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Animation {
    /// ドックの縁から滑り出て、減速して止まる。
    #[default]
    Slide,
    /// 開くときだけ、少し行き過ぎて戻る。閉じるときは `Slide` と同じ。
    Bounce,
    /// 一度に切り替わる。
    None,
}

/// 指かマウスで払う操作と、ホイールのうち、使うもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Swipe {
    /// ドックの付いた辺と平行に払って、ページを変える。
    pub pages: bool,
    /// ドックの付いた辺と垂直に払って、ダッシュボードを開閉する。
    pub dashboard: bool,
    /// ホイールを回して、ページを変える。
    pub wheel: bool,
}

impl Default for Swipe {
    fn default() -> Self {
        Self {
            pages: true,
            dashboard: true,
            wheel: true,
        }
    }
}

/// 本体に付いているが、初めはオフの機能。別のプログラムとして動く。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plugin {
    /// Amazon Music が渡さない曲名、歌手、ジャケットを補う。
    AmazonMusic,
    /// この PC で動いている Claude Code の状態を渡す。
    ClaudeCode,
    /// Codex の状態と使用量を渡す。
    Codex,
    /// Orca の中で動いているエージェントの状態と、各製品の使用量を渡す。
    Orca,
    /// T3 Code の会話の状態と、各製品の使用量を渡す。
    T3Code,
}

impl Plugin {
    /// `[plugins]` に書く名前。
    pub fn key(self) -> &'static str {
        match self {
            Self::AmazonMusic => "amazon_music",
            Self::ClaudeCode => "claude_code",
            Self::Codex => "codex",
            Self::Orca => "orca",
            Self::T3Code => "t3_code",
        }
    }
}

/// 1つ以上のページ。
#[derive(Debug, Default, PartialEq)]
pub struct Pages {
    first: Page,
    rest: Vec<Page>,
}

impl Pages {
    /// `id` のページ。読み込み直す前の設定から得た番号で、もうページがなければ、最初のページ。
    pub fn get(&self, id: PageId) -> &Page {
        id.0.checked_sub(1)
            .and_then(|index| self.rest.get(index))
            .unwrap_or(&self.first)
    }

    /// 先頭から `index` 番目のページの番号。なければ、最初のページ。
    pub fn id(&self, index: usize) -> PageId {
        PageId(if index <= self.last() { index } else { 0 })
    }

    /// 最後のページが、先頭から何番目か。
    pub fn last(&self) -> usize {
        self.rest.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Page> {
        iter::once(&self.first).chain(&self.rest)
    }
}

/// `Pages` の中で、何番目のページか。既定は、最初に表示するページ。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PageId(usize);

impl PageId {
    pub fn index(self) -> usize {
        self.0
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Page {
    /// ほかのページと重ならない名前。
    pub id: String,
    pub grid: Grid,
    pub tiles: Vec<Tile>,
}

impl Page {
    /// `picture` と同じ画像を出すタイルがあるか。見せ方は、違ってもよい。
    pub fn shows_files_of(&self, picture: &Picture) -> bool {
        let mut widgets = self.tiles.iter().map(|tile| &tile.widget);
        widgets
            .any(|widget| matches!(widget, Widget::Picture(shown) if shown.shares_files(picture)))
    }
}

/// ページを区切るマス目。列も行も 1 以上、`MAX` 以下。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grid {
    pub columns: u8,
    pub rows: u8,
}

impl Grid {
    /// 列と行それぞれの上限。
    pub const MAX: u8 = 24;
    /// 指で狙える、1マスの大きさの下限。論理ピクセル。
    pub const MIN_CELL: u32 = 64;
    /// ドックやダッシュボードの縁と、タイルの間。論理ピクセル。
    pub const MARGIN: u32 = 16;

    /// `edge` に付けたドックで、厚さの方向に並ぶマスの数。
    fn layers(self, edge: Edge) -> u8 {
        if edge.is_vertical() {
            self.columns
        } else {
            self.rows
        }
    }

    /// `edge` に付けたドックで、どのマスも `MIN_CELL` 以上になる厚さ。
    fn depth(self, edge: Edge, gap: u32) -> u32 {
        let count = u32::from(self.layers(edge));
        Self::MARGIN * 2 + gap * (count - 1) + Self::MIN_CELL * count
    }
}

impl Default for Grid {
    fn default() -> Self {
        Self {
            columns: 12,
            rows: 2,
        }
    }
}

/// グリッドに置いたウィジェット。グリッドの中に収まり、同じページのほかのタイルと重ならない。
#[derive(Debug, PartialEq)]
pub struct Tile {
    pub place: Place,
    pub colors: TileColors,
    pub widget: Widget,
}

#[cfg(test)]
impl Tile {
    pub fn new(place: Place, widget: Widget) -> Self {
        Self {
            place,
            colors: TileColors::default(),
            widget,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Widget {
    Button(Button),
    /// 再生中の曲と、その操作。
    Media {
        /// 曲の絵を出すか。
        artwork: bool,
    },
    /// 全体とアプリごとの音量。
    Volume,
    /// 既定のマイクの消音と音量。
    Microphone,
    /// モニターごとの明るさ。
    Brightness,
    /// 始める前に並べる分数。1つ以上。
    Timer(Vec<u32>),
    /// AI エージェントの状態。
    Agents {
        /// 最後の返答の書き出しを出すか。
        replies: bool,
    },
    /// 選んだ画像か、フォルダーの画像。
    Picture(Picture),
    View(View),
}

impl Widget {
    pub fn kind(&self) -> Kind {
        match self {
            Self::Button(_) => Kind::Button,
            Self::Media { .. } => Kind::Media,
            Self::Volume => Kind::Volume,
            Self::Microphone => Kind::Microphone,
            Self::Brightness => Kind::Brightness,
            Self::Timer(_) => Kind::Timer,
            Self::Agents { .. } => Kind::Agents,
            Self::Picture(_) => Kind::Picture,
            Self::View(View::Clock { .. }) => Kind::Clock,
            Self::View(View::Calendar { .. }) => Kind::Calendar,
            Self::View(View::Events { .. }) => Kind::Events,
            Self::View(View::System(_)) => Kind::System,
            Self::View(View::Usage(_)) => Kind::Usage,
        }
    }
}

/// 見るだけのウィジェット。
#[derive(Debug, PartialEq)]
pub enum View {
    /// 時刻と日付。
    Clock { date: bool, seconds: bool },
    /// 今月のカレンダー。
    Calendar {
        /// 祝日の色と名前を出すか。
        holidays: bool,
        /// 予定のある日に、カレンダーの色の点を出すか。
        events: bool,
    },
    /// この先の予定。
    Events {
        /// 場所を出すか。
        location: bool,
    },
    /// PC のリソース。出す順に並べる。空でなく、重複もない。
    System(Vec<Metric>),
    /// AI の製品の使用量。出す順に並べる。空でなく、重複もない。
    Usage(Vec<Product>),
}

#[derive(Debug, PartialEq)]
pub struct Button {
    pub label: String,
    pub icon: Icon,
    /// なければ、押しても何も起きない。
    pub action: Option<Action>,
}

#[derive(Debug, PartialEq)]
pub enum Icon {
    /// 起動先のアイコン。`Action::Launch` のボタンだけが使う。
    Target,
    /// Segoe Fluent Icons の文字。
    Glyph(char),
    /// 画像かアイコンのファイル。設定ファイルの場所が絶対パスなら、これも絶対パス。
    File(PathBuf),
    None,
}

/// ボタンを押したときにすること。
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// エクスプローラーで開くのと同じように開く。
    Launch {
        /// 実行ファイル、ファイル、フォルダー、URL、`shell:` のどれか。
        path: String,
        args: Vec<String>,
    },
    /// 前面のウィンドウに、キーを順に送る。空にはならない。
    Keys(Vec<KeyChord>),
    /// 同じ `Pages` の、別のページを表示する。
    Page(PageId),
    /// 次のページを表示する。最後のページの次は、最初に戻る。
    NextPage,
    /// ダッシュボードを開くか、閉じる。
    Dashboard,
    /// Skimado の設定画面を開く。
    Settings,
}

/// 設定を読めなかった理由。`Display` は、そのまま利用者に見せる文になる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    /// 誤りのある行。1 から数える。ファイルの中の誤りでなければ `None`。
    line: Option<usize>,
    message: String,
}

impl ConfigError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            line: None,
            message: message.into(),
        }
    }

    pub fn line(&self) -> Option<usize> {
        self.line
    }

    /// 行番号のない文。
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(line) = self.line {
            write!(f, "{}", text::config::line_start(line))?;
        }
        f.write_str(&self.message)
    }
}

impl Error for ConfigError {}

/// 起動時の引数（プログラム名と `--settings` を除く）から、設定ファイルの絶対パスを決める。
///
/// 引数がなければ、`usual` のフォルダーに置く。
pub fn path(
    usual: Option<PathBuf>,
    args: impl IntoIterator<Item = OsString>,
) -> Result<PathBuf, ConfigError> {
    let args: Vec<_> = args.into_iter().collect();
    match &args[..] {
        [] => {
            let dir =
                usual.ok_or_else(|| ConfigError::new(text::config::config_folder_unknown()))?;
            Ok(dir.join("config.toml"))
        }
        [flag, path] if flag == "--config" => path::absolute(path)
            .map_err(|error| ConfigError::new(text::config::path_unusable(&error))),
        _ => Err(ConfigError::new(text::config::arguments())),
    }
}

/// `text` が、`most` 文字までの、見えるとおりの1行か。
///
/// 改行のほかに、文字の向きを変えたり、見えなかったりする記号も断る。
pub fn is_plain_line(text: &str, most: usize) -> bool {
    (1..=most).contains(&text.chars().count()) && !text.contains(is_unseen)
}

/// `text` を、`most` 文字までの、見えるとおりの1行に直す。何も残らなければ、空になる。
pub fn plain_line(text: &str, most: usize) -> String {
    let seen: String = text
        .replace(is_unseen, " ")
        .trim()
        .chars()
        .take(most)
        .collect();
    seen.trim_end().to_owned()
}

fn is_unseen(letter: char) -> bool {
    letter.is_control()
        || matches!(letter, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// 設定ファイルがなければ、例を書き出す。
pub fn create_if_missing(path: &Path) -> Result<(), ConfigError> {
    match write_example(path) {
        Ok(()) => log::info!("設定ファイルの例を書き出しました: {}", path.display()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => {
            return Err(ConfigError::new(text::config::create_failed(
                path.display(),
                &error,
            )));
        }
    }
    Ok(())
}

fn write_example(path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // 有無を先に調べると、その直後に保存された設定を上書きしうる。
    File::create_new(path)?.write_all(example().as_bytes())
}

/// 今の言語の例。
fn example() -> &'static str {
    match text::language() {
        Language::Japanese => EXAMPLE,
        Language::English => ENGLISH_EXAMPLE,
        Language::SimplifiedChinese => CHINESE_EXAMPLE,
    }
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;
    use crate::test_dir::TestDir;

    fn load(path: &Path) -> Result<Config, ConfigError> {
        ConfigFile::new(path.to_owned()).load_or_create()
    }

    #[test]
    fn missing_file_is_created_from_the_example() {
        let dir = TestDir::new("config");
        let path = dir.path().join("Skimado").join("config.toml");
        let config = load(&path).unwrap();
        assert!(!config.pages.first.tiles.is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), EXAMPLE);
    }

    /// 並びと値は同じで、ボタンの名前と、日本の祝日だけが違う。
    #[test]
    fn examples_of_other_languages_have_the_same_values() {
        fn strip(value: &mut toml::Value) {
            match value {
                toml::Value::Table(table) => {
                    table.remove("label");
                    table.remove("holidays");
                    table.iter_mut().for_each(|(_, value)| strip(value));
                }
                toml::Value::Array(values) => values.iter_mut().for_each(strip),
                _ => {}
            }
        }
        let values = |text: &str| {
            let mut value = toml::Value::Table(text.parse().unwrap());
            strip(&mut value);
            value
        };
        for example in [ENGLISH_EXAMPLE, CHINESE_EXAMPLE] {
            assert_eq!(values(example), values(EXAMPLE));
            assert_eq!(
                example.lines().count(),
                EXAMPLE.lines().count() + 1,
                "説明の行も同じ。祝日の行だけが多い"
            );
            parse(example, Path::new("")).unwrap();
            let is_kana = |letter: char| ('\u{3041}'..='\u{30ff}').contains(&letter);
            assert!(!example.contains(is_kana));
        }
        let is_wide = |letter: char| ('\u{3000}'..='\u{9fff}').contains(&letter);
        assert!(!ENGLISH_EXAMPLE.contains(is_wide));
    }

    #[test]
    fn the_sample_in_the_readme_can_be_used() {
        let readme = include_str!("../../README.md");
        let (_, rest) = readme.split_once("```toml\n").unwrap();
        let (sample, _) = rest.split_once("```").unwrap();
        let config = parse::parse(sample, Path::new("")).unwrap();
        assert_eq!(config.pages.first.tiles.len(), 3);
    }

    #[test]
    fn existing_file_is_read_and_left_as_it_is() {
        let dir = TestDir::new("existing-config");
        let path = dir.path().join("config.toml");
        fs::write(&path, "version = 3").unwrap();
        assert_eq!(load(&path).unwrap_err().line, Some(1));
        assert_eq!(fs::read_to_string(&path).unwrap(), "version = 3");
    }

    #[test]
    fn only_the_place_of_the_dock_decides_whether_it_moves() {
        let read = |lines: &str| {
            let text = format!("version = 1\n{lines}\n[[pages]]\nid = \"main\"");
            parse(&text, Path::new("")).unwrap()
        };
        let before = read("");
        for (lines, expected) in [
            ("[look]\ngap = 4", true),
            ("[swipe]\npages = false", true),
            ("[dock]\ngrid = { columns = 6, rows = 2 }", true),
            ("[dock]\nedge = \"top\"", false),
            ("[dock]\nthickness = 241", false),
            ("[monitor]\nselect = { name = \"A\" }", false),
            ("[[dashboard.pages]]\nid = \"board\"", false),
        ] {
            assert_eq!(read(lines).is_placed_like(&before), expected, "{lines}");
        }
    }

    #[test]
    fn relative_icon_is_found_next_to_the_config_file() {
        let dir = TestDir::new("relative-icon");
        let path = dir.path().join("config.toml");
        let tile = |column: u8, file: &str| {
            format!(
                "[[pages.tiles]]\nwidget = \"button\"\npos = [{column}, 1]\nlabel = \"\"\n\
                 icon = {{ file = '{file}' }}\naction = {{ type = \"keys\", keys = \"F5\" }}\n"
            )
        };
        let text = [
            "version = 1\n[[pages]]\nid = \"main\"\n",
            &tile(1, r"icons\a.png"),
            &tile(2, r"C:\icons\b.png"),
        ]
        .concat();
        fs::write(&path, text).unwrap();
        let config = load(&path).unwrap();
        let icons: Vec<_> = config
            .pages
            .first
            .tiles
            .iter()
            .map(|tile| {
                let Widget::Button(button) = &tile.widget else {
                    panic!("ボタンではない");
                };
                &button.icon
            })
            .collect();
        assert_eq!(
            icons,
            [
                &Icon::File(dir.path().join(r"icons\a.png")),
                &Icon::File(r"C:\icons\b.png".into()),
            ]
        );
    }

    #[test]
    fn location_can_be_changed_only_with_the_config_argument() {
        let usual = || Some(PathBuf::from(r"C:\usual"));
        let path = |args: &[&str]| path(usual(), args.iter().map(OsString::from));
        let here = env::current_dir().unwrap();
        assert_eq!(path(&["--config", "a b.toml"]), Ok(here.join("a b.toml")));
        assert_eq!(path(&[]), Ok(r"C:\usual\config.toml".into()));
        for args in [&["--config"][..], &["--confg", "a.toml"], &["a.toml"]] {
            assert!(path(args).is_err(), "{args:?}");
        }
    }
}
