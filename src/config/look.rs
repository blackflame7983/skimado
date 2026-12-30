//! `[look]` の設定。

use crate::text;

use std::{
    fmt,
    ops::RangeInclusive,
    sync::{Mutex, PoisonError},
};

use serde::Deserialize;
use toml::Spanned;

use super::{ConfigError, parse::Source, schema};

/// 見た目。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    /// 元にする配色。
    pub colors: Colors,
    /// ドックとダッシュボードの板の色。`None` なら、`colors` の色。
    pub background: Option<Rgb>,
    /// タイルの色。`None` なら、`colors` の色。
    pub tile: Option<Rgb>,
    /// 文字の色。`None` なら、タイルの色の上で読める色。
    pub text: Option<Rgb>,
    /// 強調の色。`None` なら、`colors` に合う色。
    pub accent: Option<Rgb>,
    /// `None` なら、ふつうの書体。
    pub font: Option<FontName>,
    pub icons: IconStyle,
    /// 板とタイルの質感。
    pub material: Material,
    /// 角の丸み。論理ピクセル。
    pub radius: u32,
    /// タイルとタイルの間。論理ピクセル。
    pub gap: u32,
    /// リソースの棒を、なめらかに動かすか。
    pub smooth: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            colors: Colors::default(),
            background: None,
            tile: None,
            text: None,
            accent: None,
            font: None,
            icons: IconStyle::default(),
            material: Colors::default().material(),
            radius: Colors::default().radius(),
            gap: 12,
            smooth: true,
        }
    }
}

impl Look {
    pub const RADIUS: RangeInclusive<u32> = 0..=24;
    pub const GAP: RangeInclusive<u32> = 4..=24;

    /// 初めから選べるテーマにしたもの。フォント、アイコン、タイルの間、棒の動きは、
    /// 今のまま。
    pub fn preset(self, colors: Colors) -> Self {
        Self {
            colors,
            font: self.font,
            icons: self.icons,
            material: colors.material(),
            radius: colors.radius(),
            gap: self.gap,
            smooth: self.smooth,
            ..Self::default()
        }
    }

    /// 自分で決めた `paint`。
    pub fn paint(&self, paint: Paint) -> Option<Rgb> {
        match paint {
            Paint::Background => self.background,
            Paint::Tile => self.tile,
            Paint::Text => self.text,
            Paint::Accent => self.accent,
        }
    }

    pub fn painted(mut self, paint: Paint, color: Option<Rgb>) -> Self {
        let place = match paint {
            Paint::Background => &mut self.background,
            Paint::Tile => &mut self.tile,
            Paint::Text => &mut self.text,
            Paint::Accent => &mut self.accent,
        };
        *place = color;
        self
    }
}

/// `[look]` で、自分で決められる色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paint {
    Background,
    Tile,
    Text,
    Accent,
}

impl Paint {
    pub const ALL: [Self; 4] = [Self::Background, Self::Tile, Self::Text, Self::Accent];

    /// 設定ファイルに書く名前。
    pub fn key(self) -> &'static str {
        match self {
            Self::Background => "background",
            Self::Tile => "tile",
            Self::Text => "text",
            Self::Accent => "accent",
        }
    }
}

/// 配色。初めから選べるテーマでもある。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Colors {
    #[default]
    Gray,
    Black,
    Navy,
    Forest,
    Sunset,
    Coffee,
    White,
    Mist,
    Paper,
    Wisteria,
    Sakura,
    Clay,
    Slate,
    Dawn,
    Night,
}

impl Colors {
    /// 暗いもの、明るいもの、質感のあるものの順。
    pub const ALL: [Self; 15] = [
        Self::Gray,
        Self::Black,
        Self::Navy,
        Self::Forest,
        Self::Sunset,
        Self::Coffee,
        Self::White,
        Self::Mist,
        Self::Paper,
        Self::Wisteria,
        Self::Sakura,
        Self::Clay,
        Self::Slate,
        Self::Dawn,
        Self::Night,
    ];

    /// 設定ファイルに書く名前。
    pub fn key(self) -> &'static str {
        match self {
            Self::Gray => "gray",
            Self::Black => "black",
            Self::Navy => "navy",
            Self::Forest => "forest",
            Self::Sunset => "sunset",
            Self::Coffee => "coffee",
            Self::White => "white",
            Self::Mist => "mist",
            Self::Paper => "paper",
            Self::Wisteria => "wisteria",
            Self::Sakura => "sakura",
            Self::Clay => "clay",
            Self::Slate => "slate",
            Self::Dawn => "dawn",
            Self::Night => "night",
        }
    }

    /// 初めから選べるテーマとしての名前。
    pub fn label(self) -> &'static str {
        match self {
            Self::Gray => text::colors::gray(),
            Self::Black => text::colors::black(),
            Self::Navy => text::colors::navy(),
            Self::Forest => text::colors::forest(),
            Self::Sunset => text::colors::sunset(),
            Self::Coffee => text::colors::coffee(),
            Self::White => text::colors::white(),
            Self::Mist => text::colors::mist(),
            Self::Paper => text::colors::paper(),
            Self::Wisteria => text::colors::wisteria(),
            Self::Sakura => text::colors::sakura(),
            Self::Clay => text::colors::clay(),
            Self::Slate => text::colors::slate(),
            Self::Dawn => text::colors::dawn(),
            Self::Night => text::colors::night(),
        }
    }

    /// この配色に合う質感。
    pub fn material(self) -> Material {
        match self {
            Self::Clay | Self::Slate => Material::Soft,
            Self::Dawn | Self::Night => Material::Glass,
            _ => Material::Flat,
        }
    }

    /// この配色に合う、角の丸み。
    pub fn radius(self) -> u32 {
        match self {
            Self::Gray | Self::White => 8,
            Self::Black => 6,
            Self::Navy | Self::Coffee => 10,
            Self::Forest | Self::Mist => 12,
            Self::Sunset | Self::Wisteria => 16,
            Self::Sakura => 14,
            Self::Paper => 4,
            Self::Clay | Self::Slate | Self::Dawn | Self::Night => 18,
        }
    }
}

/// 1枚のタイルだけの色。`None` なら、全体と同じ。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TileColors {
    pub accent: Option<Rgb>,
    pub background: Option<Rgb>,
    pub text: Option<Rgb>,
}

/// 板とタイルの質感。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Material {
    /// 1色で塗る。
    #[default]
    Flat,
    /// 影で、タイルを浮かせる。
    Soft,
    /// 板を塗らずに、後ろのデスクトップを見せる。タイルは、すりガラスにする。
    Glass,
}

impl Material {
    /// 設定ファイルに書く名前。
    pub fn key(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Soft => "soft",
            Self::Glass => "glass",
        }
    }
}

/// ボタンのアイコンの見せ方。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IconStyle {
    /// アプリの絵のまま。
    #[default]
    Plain,
    /// 同じ形の台に載せる。
    Plate,
}

impl IconStyle {
    /// 設定ファイルに書く名前。
    pub fn key(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Plate => "plate",
        }
    }
}

/// フォントの名前。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontName(pub &'static str);

impl FontName {
    /// 空の名前と、長すぎる名前は使えない。
    ///
    /// 同じ名前は1回しか覚えないので、設定を何度読んでも、メモリは増え続けない。
    pub fn new(name: &str) -> Option<Self> {
        static KNOWN: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 64 || name.contains(char::is_control) {
            return None;
        }
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        let held = known.iter().find(|held| **held == name).copied();
        Some(Self(held.unwrap_or_else(|| {
            let new: &'static str = Box::leak(name.into());
            known.push(new);
            new
        })))
    }
}

/// `0xRRGGBB` で表した色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u32);

impl Rgb {
    /// `#RRGGBB` の形だけを読む。
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#')?;
        // from_str_radix は、先頭の + も受け付ける。
        let is_valid = digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit());
        let color = u32::from_str_radix(digits, 16).ok()?;
        is_valid.then_some(Self(color))
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:06X}", self.0)
    }
}

pub fn look(source: Source, raw: schema::Look) -> Result<Look, ConfigError> {
    let default = Look::default().preset(raw.colors.unwrap_or_default());
    let within = |name, value: Option<Spanned<u32>>, range: RangeInclusive<_>, default| match value
    {
        None => Ok(default),
        Some(value) if range.contains(value.get_ref()) => Ok(value.into_inner()),
        Some(value) => Err(source.error(
            value.span(),
            text::config::number_outside(name, range.start(), range.end()),
        )),
    };
    Ok(Look {
        colors: default.colors,
        background: color(source, "background", raw.background)?,
        tile: color(source, "tile", raw.tile)?,
        text: color(source, "text", raw.text)?,
        accent: color(source, "accent", raw.accent)?,
        font: font(source, raw.font)?,
        icons: raw.icons.unwrap_or(default.icons),
        material: raw.material.unwrap_or(default.material),
        radius: within("radius", raw.radius, Look::RADIUS, default.radius)?,
        gap: within("gap", raw.gap, Look::GAP, default.gap)?,
        smooth: raw.smooth.unwrap_or(default.smooth),
    })
}

fn font(source: Source, raw: Option<Spanned<String>>) -> Result<Option<FontName>, ConfigError> {
    let read = |raw: Spanned<String>| {
        FontName::new(raw.get_ref()).ok_or_else(|| {
            let message = text::config::font_length();
            source.error(raw.span(), message)
        })
    };
    raw.map(read).transpose()
}

/// `name` に書いた色。
pub fn color(
    source: Source,
    name: &str,
    raw: Option<Spanned<String>>,
) -> Result<Option<Rgb>, ConfigError> {
    let read = |raw: Spanned<String>| {
        Rgb::parse(raw.get_ref()).ok_or_else(|| {
            source.error(raw.span(), text::config::color_format(name, raw.get_ref()))
        })
    };
    raw.map(read).transpose()
}
