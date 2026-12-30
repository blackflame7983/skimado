//! `config.toml` の書き方を写した型。値の正しさは `parse` が確かめる。

use serde::Deserialize;
use toml::Spanned;

use crate::text::Language;

use super::{
    look::{Colors, IconStyle, Material},
    picture::Fit,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub version: Spanned<u32>,
    pub language: Option<Language>,
    #[serde(default)]
    pub monitor: Monitor,
    #[serde(default)]
    pub dock: Dock,
    #[serde(default)]
    pub hotkeys: Hotkeys,
    #[serde(default)]
    pub swipe: Swipe,
    #[serde(default)]
    pub look: Look,
    #[serde(default)]
    pub plugins: Plugins,
    #[serde(default)]
    pub pages: Vec<Page>,
    #[serde(default)]
    pub dashboard: Dashboard,
    #[serde(default)]
    pub calendars: Vec<Calendar>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Calendar {
    pub name: Option<Spanned<String>>,
    pub color: Option<Spanned<String>>,
    /// 暗号化した URL。平文は受け付けない。
    pub url: Spanned<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Monitor {
    pub select: Option<MonitorSelector>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MonitorSelector {
    Auto,
    Primary,
    Name(String),
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dock {
    pub edge: Option<Spanned<Edge>>,
    pub thickness: Option<Spanned<u32>>,
    pub grid: Option<Spanned<Grid>>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hotkeys {
    pub dashboard: Option<Spanned<String>>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Swipe {
    pub pages: Option<bool>,
    pub dashboard: Option<bool>,
    pub wheel: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    pub colors: Option<Colors>,
    pub background: Option<Spanned<String>>,
    pub tile: Option<Spanned<String>>,
    pub text: Option<Spanned<String>>,
    pub accent: Option<Spanned<String>>,
    pub font: Option<Spanned<String>>,
    pub icons: Option<IconStyle>,
    pub material: Option<Material>,
    pub radius: Option<Spanned<u32>>,
    pub gap: Option<Spanned<u32>>,
    pub smooth: Option<bool>,
}

/// 取っておいたテーマのファイル。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    pub name: String,
    pub colors: Option<Colors>,
    pub background: Option<Spanned<String>>,
    pub tile: Option<Spanned<String>>,
    pub text: Option<Spanned<String>>,
    pub accent: Option<Spanned<String>>,
    pub font: Option<Spanned<String>>,
    pub icons: Option<IconStyle>,
    pub material: Option<Material>,
    pub radius: Option<Spanned<u32>>,
    pub gap: Option<Spanned<u32>>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plugins {
    pub amazon_music: Option<bool>,
    pub claude_code: Option<bool>,
    pub codex: Option<bool>,
    pub orca: Option<bool>,
    pub t3_code: Option<bool>,
    pub assistant: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dashboard {
    pub animation: Option<Animation>,
    pub grid: Option<Spanned<Grid>>,
    #[serde(default)]
    pub pages: Vec<Page>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Animation {
    Slide,
    Bounce,
    None,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Bottom,
    Top,
    Left,
    Right,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grid {
    pub columns: u32,
    pub rows: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub id: Spanned<String>,
    pub grid: Option<Spanned<Grid>>,
    #[serde(default)]
    pub tiles: Vec<Tile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tile {
    pub widget: Spanned<Kind>,
    /// 列、行。配列で受けると、余分な値が黙って捨てられる。
    pub pos: Spanned<Vec<u32>>,
    /// 幅、高さ。
    pub span: Option<Spanned<Vec<u32>>>,
    /// `icon` と `action` も、`button` だけが使う。
    pub label: Option<Spanned<String>>,
    pub icon: Option<Spanned<Icon>>,
    pub action: Option<Spanned<Action>>,
    /// `system` と `usage` が使う。
    pub show: Option<Spanned<Vec<Spanned<String>>>>,
    /// `seconds` も、`clock` だけが使う。
    pub date: Option<Spanned<bool>>,
    pub seconds: Option<Spanned<bool>>,
    /// `calendar` だけが使う。
    pub holidays: Option<Spanned<bool>>,
    /// `calendar` と `events` が使う。
    pub events: Option<Spanned<bool>>,
    /// `events` だけが使う。
    pub location: Option<Spanned<bool>>,
    /// `media` だけが使う。
    pub artwork: Option<Spanned<bool>>,
    /// `agents` だけが使う。
    pub replies: Option<Spanned<bool>>,
    /// `timer` だけが使う。
    pub minutes: Option<Spanned<Vec<Spanned<u32>>>>,
    /// ここから `shuffle` までは、`picture` だけが使う。
    pub path: Option<Spanned<String>>,
    pub fit: Option<Spanned<Fit>>,
    pub align: Option<Spanned<Vec<u32>>>,
    pub every: Option<Spanned<f64>>,
    pub shuffle: Option<Spanned<bool>>,
    /// このタイルだけの色。どの種類にも書ける。
    pub accent: Option<Spanned<String>>,
    pub background: Option<Spanned<String>>,
    pub text: Option<Spanned<String>>,
}

/// タイルの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Button,
    Media,
    Clock,
    Calendar,
    Events,
    System,
    Volume,
    Microphone,
    Brightness,
    Timer,
    Agents,
    Usage,
    Picture,
}

impl Kind {
    /// 設定ファイルに書く名前。
    pub fn name(self) -> &'static str {
        match self {
            Self::Button => "button",
            Self::Media => "media",
            Self::Clock => "clock",
            Self::Calendar => "calendar",
            Self::Events => "events",
            Self::System => "system",
            Self::Volume => "volume",
            Self::Microphone => "microphone",
            Self::Brightness => "brightness",
            Self::Timer => "timer",
            Self::Agents => "agents",
            Self::Usage => "usage",
            Self::Picture => "picture",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Icon {
    Glyph(String),
    File(String),
}

/// `type` で中身が決まる。serde がこの形を読むときは、中の値の `Spanned` を使えない。
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum Action {
    Launch {
        path: String,
        #[serde(default)]
        args: Vec<String>,
    },
    Keys {
        keys: Keys,
    },
    Page {
        to: String,
    },
    /// `{}` がないと、知らないキーを黙って捨てる。
    #[serde(rename = "next_page")]
    NextPage {},
    Dashboard {},
    Settings {},
}

/// 1つのキーか、順に押すキーの並び。
#[derive(Deserialize)]
#[serde(untagged, expecting = "wanted keys")]
pub enum Keys {
    One(String),
    Several(Vec<String>),
}
