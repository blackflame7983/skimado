//! 設定画面の色と大きさ。ドックの `[look]` を変えても、変わらない。

use gpui::{App, Pixels, Rgba, Window, px};
use gpui_kit::component::{Theme, ThemeMode};

use crate::text::{self, Language};

/// 画面の書体。
pub fn font() -> &'static str {
    match text::language() {
        Language::Japanese => "Yu Gothic UI",
        // Yu Gothic UI では、パスの「\」が円記号になる。
        Language::English => "Segoe UI",
        // 簡体字の形は、中国語の書体で決まる。
        Language::SimplifiedChinese => "Microsoft YaHei UI",
    }
}

/// タイトルバーと、左の一覧の地。`0xRRGGBB`。
pub const SIDE_HEX: u32 = 0x141517;
pub const SIDE: Rgba = color(SIDE_HEX);
pub const SIDE_HOVER: Rgba = color(0x1f2124);
pub const BACKGROUND: Rgba = color(0x1b1c1f);
pub const CARD: Rgba = color(0x26282c);
/// ボタンと選択の地。
pub const FIELD: Rgba = color(0x34373d);
pub const FIELD_HOVER: Rgba = color(0x3f434a);
/// 一覧で指しているもの。
pub const FAINT: Rgba = color(0x4b4f57);
/// オフのスイッチ。板から見分けられて、上の丸も見える明るさ。
pub const OFF: Rgba = color(0x747a83);
/// つまみの棒の、まだ通っていない所。
pub const BAR: Rgba = color(0x3b3b3b);
pub const BAR_EDGE: Rgba = color(0x858585);
/// 行を並べ替えるつまみ。
pub const GRIP: Rgba = color(0x6d727b);
pub const LINE: Rgba = color(0x33363c);
pub const TEXT: Rgba = color(0xf2f2f2);
pub const MUTED: Rgba = color(0xa8acb3);
pub const ACCENT: Rgba = color(0x5b9dff);
/// 指している、強調の色のボタン。
pub const ACCENT_HOVER: Rgba = color(0x74adff);
pub const ON_ACCENT: Rgba = color(0x0b1220);
pub const PROBLEM: Rgba = color(0xf28b82);
/// 消すボタン。
pub const DANGER: Rgba = color(0x63292c);
pub const DANGER_HOVER: Rgba = color(0x7a3236);
pub const ON_DANGER: Rgba = color(0xffc9c4);
/// 今離すと消える所。
pub const DROP: Rgba = color(0xc93a3a);
pub const OFF_THUMB: Rgba = color(0xe8e8e8);
pub const WHITE: Rgba = color(0xffffff);
/// 使えないものの濃さ。
pub const DISABLED: f32 = 0.4;

/// ページの見出し。
pub const TITLE: Pixels = px(18.);
pub const TEXT_SIZE: Pixels = px(13.);
pub const SMALL: Pixels = px(12.);
/// ボタンや欄。
pub const RADIUS: Pixels = px(6.);
/// 行を並べる板。
pub const CARD_RADIUS: Pixels = px(8.);
/// 指で押せる高さ。見た目がこれより低いものも、押せる所はこの高さにする。
pub const TOUCHABLE: Pixels = px(40.);
pub const SIDE_WIDTH: Pixels = px(164.);
/// ページの左右の余白。
pub const MARGIN: Pixels = px(20.);
/// 行を並べる所の幅の上限。広げすぎると、行の名前と右端の操作が離れて、目で追えない。
pub const COLUMN: Pixels = px(960.);
/// 板の縁と、中の文字の間。
pub const INSET: Pixels = px(16.);

/// ページの左右の余白を除いた幅。
pub fn page_width(window: &Window) -> Pixels {
    window.viewport_size().width - SIDE_WIDTH - MARGIN * 2.
}

/// 行を並べる所の幅。
pub fn column_width(window: &Window) -> Pixels {
    page_width(window).min(COLUMN)
}

const fn color(hex: u32) -> Rgba {
    let [_, red, green, blue] = hex.to_be_bytes();
    Rgba {
        r: red as f32 / 255.,
        g: green as f32 / 255.,
        b: blue as f32 / 255.,
        a: 1.,
    }
}

/// `gpui-kit` の部品の色を、画面に合わせる。
pub fn apply(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.font_family = font().into();
        theme.radius = RADIUS;
        theme.background = BACKGROUND.into();
        theme.foreground = TEXT.into();
        theme.muted_foreground = MUTED.into();
        theme.ring = ACCENT.into();
        // 選択肢の一覧。`accent` は、指しているか、選んでいる行の地。
        theme.popover = FIELD.into();
        theme.popover_foreground = TEXT.into();
        theme.accent = FAINT.into();
        theme.accent_foreground = TEXT.into();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::contrast;

    #[test]
    fn edges_and_switches_stand_out() {
        for (name, color, ground) in [
            ("オフのスイッチ", OFF, CARD),
            ("オフの丸", OFF_THUMB, OFF),
            ("色の丸の縁", BAR_EDGE, CARD),
            ("選んだ色の輪", WHITE, CARD),
        ] {
            let found = contrast(color, ground);
            assert!(found >= 3., "{name}: {found}");
        }
    }
}
