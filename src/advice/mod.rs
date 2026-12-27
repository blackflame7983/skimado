//! タイルの大きさと並びの、おすすめ。設定画面と、AI からの変更が、同じものを使う。

mod pack;
mod sight;

use gpui::{Pixels, Size, px, size};

use crate::{
    config::{Board, Config},
    surface::{self, Topology},
};

pub use self::{pack::Sheet, sight::sight};

/// `used` の後ろに足す、`count` ページの名前。
pub fn new_names<'a>(used: impl Iterator<Item = &'a str>, count: usize) -> Vec<String> {
    let used: Vec<_> = used.collect();
    (used.len() + 1..)
        .map(|number| format!("ページ{number}"))
        .filter(|name| !used.contains(&name.as_str()))
        .take(count)
        .collect()
}

/// ドックを置くモニターがわからないときに使う、画面の大きさ。
const SCREEN: Size<Pixels> = size(px(1920.), px(1200.));

/// 実物の `board` の大きさ。
pub fn actual(config: &Config, topology: Option<&Topology>, board: Board) -> Size<Pixels> {
    let monitor = topology.and_then(|topology| surface::select(topology, &config.monitor).ok());
    let screen = monitor.map_or(SCREEN, |monitor| {
        size(monitor.rect.width(), monitor.rect.height())
            .map(|side| px(side as f32 * 96. / monitor.dpi as f32))
    });
    let is_vertical = config.dock.edge.is_vertical();
    let whole = match is_vertical {
        true => screen.width,
        false => screen.height,
    };
    // 実物と同じく、画面の半分まで。
    let thickness = px(config.dock.thickness as f32).min(whole / 2.);
    let depth = match board {
        Board::Dock => thickness,
        Board::Dashboard => whole - thickness,
    };
    match is_vertical {
        true => size(depth, screen.height),
        false => size(screen.width, depth),
    }
}
