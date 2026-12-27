//! 今の見た目を JSON で見せ、頼まれた色と質感を設定に書く。

use std::path::Path;

use gpui::Rgba;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use super::revision;
use crate::{
    config::{self, Change, Colors, Config, IconStyle, Look, Material, Paint, Rgb, ThemeFolder},
    theme::Theme,
};

/// 文字とタイルのコントラストの下限。これより低いと、離れて読めない。
const TEXT: f32 = 4.5;
/// 強調の色とタイルのコントラストの下限。棒と、今日の丸に使う。
const ACCENT: f32 = 3.;
/// 板とタイルのコントラストが、これより低いと、タイルの形が見えにくい。
const EDGE: f32 = 1.08;

/// `change_look` の引数。書いたものだけを変える。色は、`null` なら元のテーマの色に戻す。
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Wanted {
    revision: String,
    base: Option<String>,
    #[serde(deserialize_with = "given")]
    background: Option<Option<String>>,
    #[serde(deserialize_with = "given")]
    tile: Option<Option<String>>,
    #[serde(deserialize_with = "given")]
    text: Option<Option<String>>,
    #[serde(deserialize_with = "given")]
    accent: Option<Option<String>>,
    icons: Option<IconStyle>,
    material: Option<Material>,
    radius: Option<u32>,
    gap: Option<u32>,
    pub save_as: Option<String>,
    pub check_only: bool,
}

/// 書いていないことと、`null` を区別する。
fn given<'de, D: Deserializer<'de>>(raw: D) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(raw).map(Some)
}

/// 今の見た目と、選べるテーマ。
pub fn describe(text: &str, config: &Config, themes: &ThemeFolder) -> Value {
    let presets = Colors::ALL.map(|colors| {
        let look = Look::default().preset(colors);
        let mut shown = seen(&look);
        shown["base"] = colors.key().into();
        shown["name"] = colors.label().into();
        shown["material"] = look.material.key().into();
        shown
    });
    let (saved, _) = themes.list();
    let saved: Vec<_> = saved.into_iter().map(|theme| theme.name).collect();
    json!({
        "revision": revision(text),
        "look": shown(&config.look),
        "presets": presets,
        "saved_themes": saved,
    })
}

/// 設定に書いてある値と、それで見える色。
pub fn shown(look: &Look) -> Value {
    let own = |paint| look.paint(paint).map(|color| color.to_string());
    let theme = Theme::new(look);
    let [text, accent, edge] = theme
        .contrasts()
        .map(|value| f64::from((value * 10.).round()) / 10.);
    let mut notes = Vec::new();
    if look.material == Material::Flat && edge < f64::from(EDGE) {
        notes.push("板とタイルの色が近いので、タイルの形が見えにくくなっています");
    }
    if look.material == Material::Glass && look.tile.is_some() {
        notes.push(
            "tile の色を決めているので、タイルは透けません。透かすなら tile を null にしてください",
        );
    }
    json!({
        "base": look.colors.key(),
        "background": own(Paint::Background),
        "tile": own(Paint::Tile),
        "text": own(Paint::Text),
        "accent": own(Paint::Accent),
        "icons": look.icons.key(),
        "material": look.material.key(),
        "radius": look.radius,
        "gap": look.gap,
        "seen_colors": seen(look),
        "contrast_with_tile": { "text": text, "accent": accent },
        "notes": notes,
    })
}

/// 画面に出る、4つの色。
fn seen(look: &Look) -> Value {
    let theme = Theme::new(look);
    let hex = |color: Rgba| {
        let [r, g, b] = [color.r, color.g, color.b].map(|value| (value * 255.).round() as u8);
        format!("#{r:02X}{g:02X}{b:02X}")
    };
    json!({
        "background": hex(theme.background),
        "tile": hex(theme.tile),
        "text": hex(theme.text),
        "accent": hex(theme.accent),
    })
}

/// `wanted` のとおりにした見た目と、設定の中身。
pub fn apply(
    text: &str,
    folder: &Path,
    config: &Config,
    themes: &ThemeFolder,
    wanted: &Wanted,
) -> Result<(Look, String), String> {
    if wanted.revision != revision(text) {
        return Err(
            "revision が今のものと違います。読んだあとに設定が変わったので、get_look で読み直して\
             ください"
                .into(),
        );
    }
    let mut look = match &wanted.base {
        Some(base) => start(base, config, themes)?,
        None => config.look,
    };
    let paints = [
        (Paint::Background, &wanted.background),
        (Paint::Tile, &wanted.tile),
        (Paint::Text, &wanted.text),
        (Paint::Accent, &wanted.accent),
    ];
    for (paint, color) in paints {
        let Some(color) = color else { continue };
        let read = |color: &String| {
            Rgb::parse(color).ok_or_else(|| {
                format!(
                    "{} は、\"#5B9DFF\" のように、# と6桁の16進数で書いてください",
                    paint.key()
                )
            })
        };
        look = look.painted(paint, color.as_ref().map(read).transpose()?);
    }
    look.icons = wanted.icons.unwrap_or(look.icons);
    look.material = wanted.material.unwrap_or(look.material);
    look.radius = wanted.radius.unwrap_or(look.radius);
    look.gap = wanted.gap.unwrap_or(look.gap);

    let [text_contrast, accent_contrast, _] = Theme::new(&look).contrasts();
    for (name, found, least) in [
        ("text", text_contrast, TEXT),
        ("accent", accent_contrast, ACCENT),
    ] {
        if found < least {
            return Err(format!(
                "{name} とタイルのコントラストが {found:.1} で、見えにくくなります。{least} 以上になる\
                 ように、どちらかの明るさを変えてください"
            ));
        }
    }
    if look == config.look {
        return Ok((look, text.to_owned()));
    }
    let message = |error: config::ConfigError| error.message().to_owned();
    let edited = Change::Look(look).apply(text).map_err(message)?;
    // 値の範囲と、ドックの厚さに収まるかは、ここでわかる。
    let read = config::parse(&edited, folder).map_err(message)?;
    Ok((read.look, edited))
}

/// 元にするテーマの見た目。`base` は、初めからあるテーマか、取っておいたテーマの名前。
fn start(base: &str, config: &Config, themes: &ThemeFolder) -> Result<Look, String> {
    let is = |colors: &Colors| colors.key() == base || colors.label() == base;
    if let Some(colors) = Colors::ALL.into_iter().find(is) {
        return Ok(config.look.preset(colors));
    }
    let (saved, _) = themes.list();
    let found = saved.iter().find(|theme| theme.name == base);
    let found = found.map(|theme| theme.fitted(&config.look, config.max_gap()));
    found.ok_or_else(|| {
        format!(
            "「{base}」というテーマはありません。get_look の presets の base か、saved_themes から\
             選んでください"
        )
    })
}

/// `name` で、テーマを新しく取っておけるか。前のものは戻せないので、置き換えない。
pub fn check_name(themes: &ThemeFolder, name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("テーマの名前が空です".into());
    }
    let (saved, _) = themes.list();
    match saved.iter().any(|theme| theme.name == name.trim()) {
        true => Err(format!(
            "「{name}」というテーマは、もうあります。別の名前にしてください"
        )),
        false => Ok(()),
    }
}
