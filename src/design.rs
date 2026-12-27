//! `DESIGN.md` に書いた数値が、コードと同じかを確かめる。

use std::{collections::BTreeMap, fs, path::Path};

use gpui::{Pixels, Rgba, px, size};

use crate::{
    config::Look,
    settings::style,
    theme::Theme,
    ui::tile,
    widgets::part::{self, MIN_BUTTON},
};

fn read(path: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap()
}

/// 先頭の YAML の、`rounded.dock.tile` のような名前と、その値。
fn tokens() -> BTreeMap<String, String> {
    let text = read("DESIGN.md");
    let head = text.split("---").nth(1).expect("先頭の YAML");
    let mut parents: Vec<&str> = Vec::new();
    let mut tokens = BTreeMap::new();
    for line in head.lines().filter(|line| !line.trim().is_empty()) {
        let (name, value) = line.split_once(':').expect("名前と値");
        parents.truncate((name.len() - name.trim_start().len()) / 2);
        parents.push(name.trim());
        if !value.trim().is_empty() {
            let value = value.trim().trim_matches('"').to_owned();
            tokens.insert(parents.join("."), value);
        }
    }
    tokens
}

#[test]
fn numbers_in_the_design_document_match_the_code() {
    let length = |length: Pixels| format!("{}px", length.as_f32());
    let color = |color: Rgba| {
        let [r, g, b] = [color.r, color.g, color.b].map(|part| (part * 255.).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    };
    let dock = Theme::new(&Look::default());
    let padding = |side: f32| length(part::inner(size(px(side), px(side)), &dock).left());

    let mut found = tokens();
    for (name, expected) in [
        ("colors.primary", color(dock.accent)),
        ("colors.on-primary", color(dock.on_accent)),
        ("colors.dock.background", color(dock.background)),
        ("colors.dock.tile", color(dock.tile)),
        ("colors.dock.button", color(dock.button)),
        ("colors.dock.text", color(dock.text)),
        ("colors.dock.muted", color(dock.muted)),
        ("colors.dock.warning", color(dock.warning)),
        ("colors.dock.done", color(dock.done)),
        ("colors.settings.side", color(style::SIDE)),
        ("colors.settings.background", color(style::BACKGROUND)),
        ("colors.settings.card", color(style::CARD)),
        ("colors.settings.field", color(style::FIELD)),
        ("colors.settings.line", color(style::LINE)),
        ("colors.settings.text", color(style::TEXT)),
        ("colors.settings.muted", color(style::MUTED)),
        ("typography.settings-title.fontSize", length(style::TITLE)),
        (
            "typography.settings-body.fontSize",
            length(style::TEXT_SIZE),
        ),
        ("typography.settings-note.fontSize", length(style::SMALL)),
        ("rounded.dock.tile", length(dock.radius)),
        ("rounded.dock.inner", length(dock.inner_radius)),
        ("rounded.settings.card", length(style::CARD_RADIUS)),
        ("rounded.settings.control", length(style::RADIUS)),
        ("spacing.dock.margin", length(tile::MARGIN)),
        ("spacing.dock.tile-gap", length(dock.tile_gap)),
        ("spacing.dock.inner-gap", length(dock.gap)),
        ("spacing.dock.tile-padding", padding(200.)),
        ("spacing.dock.large-tile-padding", padding(400.)),
        ("spacing.dock.min-button", length(MIN_BUTTON)),
        ("spacing.settings.margin", length(style::MARGIN)),
        ("spacing.settings.inset", length(style::INSET)),
        ("spacing.settings.touch", length(style::TOUCHABLE)),
    ] {
        assert_eq!(found.remove(name), Some(expected), "{name}");
    }
    // 確かめていない数値を、文書に残さない。
    let unchecked = |name: &&String| {
        let mut groups = ["colors.", "rounded.", "spacing.dock", "spacing.settings"].iter();
        groups.any(|group| name.starts_with(group)) || name.ends_with("fontSize")
    };
    let rest: Vec<_> = found.keys().filter(unchecked).collect();
    assert!(rest.is_empty(), "コードと比べていない: {rest:?}");
}

/// 余白と間隔に、`DESIGN.md` の段階にない長さを直に書いていないか。
#[test]
fn spacing_stays_on_the_scale() {
    const SETTERS: [&str; 17] = [
        "gap", "gap_x", "gap_y", "p", "px", "py", "pt", "pr", "pb", "pl", "m", "mx", "my", "mt",
        "mr", "mb", "ml",
    ];
    let tokens = tokens();
    let scale = tokens
        .iter()
        .filter(|(name, _)| name.starts_with("spacing.scale."));
    let scale: Vec<f32> = scale
        .map(|(_, value)| value.trim_end_matches("px").parse().unwrap())
        .chain([0.])
        .collect();
    let mut seen = 0;
    for folder in ["src/settings", "src/ui", "src/widgets"] {
        for file in fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(folder)).unwrap() {
            let path = file.unwrap().path();
            let text = fs::read_to_string(&path).unwrap();
            for (number, line) in text.lines().enumerate() {
                for setter in SETTERS {
                    let call = format!(".{setter}(px(");
                    let calls = line.split(&call).skip(1);
                    let lengths = calls.filter_map(|rest| rest.split_once("))"));
                    for length in lengths.filter_map(|(length, _)| length.parse::<f32>().ok()) {
                        let place = format!("{}:{}", path.display(), number + 1);
                        assert!(scale.contains(&length), "{place} の {length} px");
                        seen += 1;
                    }
                }
            }
        }
    }
    assert!(seen > 50, "{seen} か所しか見つからない");
}
