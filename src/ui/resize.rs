//! ドックの内側の縁を引いて、厚さを変える操作。
//!
//! 引いている間は、目安の線だけを動かす。予約と設定を変えるのは、離したときの1回だけ。

use std::{ops::RangeInclusive, time::Duration};

use gpui::{
    Bounds, Div, ParentElement as _, Pixels, Point, Rgba, Size, Styled as _, TouchId, div, point,
    px, size,
};

use super::tile::MARGIN;
use crate::{config::Edge, text, theme::Theme, widgets::part::placed};

/// 指が縁を押したままにしてから、引けるようになるまでの時間。すぐに引けるようにすると、払って
/// ダッシュボードを開く操作とぶつかる。
pub const HOLD: Duration = Duration::from_millis(500);
/// 指で押さえられる、縁からの深さ。余白は指より細いので、タイルの縁の余白まで広げる。
const REACH: Pixels = px(28.);
/// 厚さの刻み。
const STEP: u32 = 4;
/// 持ってからこれより動くまでは、引いたことにしない。指は、止めたつもりでも 9 px 転がることがある。
const MOUSE_SLACK: Pixels = px(2.);
const FINGER_SLACK: Pixels = px(12.);
const LINE: Pixels = px(6.);
/// 厚さを書く札と、線から離す長さ。
const LABEL: Size<Pixels> = size(px(168.), px(52.));
const AWAY: Pixels = px(14.);

/// 縁を持っているもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    Mouse,
    Finger(TouchId),
}

/// 縁を引いているところ。厚さは、どれも論理ピクセル。
#[derive(Debug)]
pub struct Resize {
    pub holder: Holder,
    /// 引いた長さを数え始める `depth`。
    start: Pixels,
    from: u32,
    /// 引き始めたか。
    pub is_moving: bool,
    limits: RangeInclusive<u32>,
    /// 今離したときの厚さ。
    pub to: u32,
}

impl Resize {
    /// 厚さ `from` のドックの縁を、`depth` が `start` のところで持った。
    pub fn new(holder: Holder, start: Pixels, from: u32, limits: RangeInclusive<u32>) -> Self {
        Self {
            holder,
            start,
            from,
            is_moving: false,
            limits,
            to: from,
        }
    }

    /// `depth` が `depth` のところまで引いた。
    pub fn follow(&mut self, depth: Pixels) {
        let slack = match self.holder {
            Holder::Mouse => MOUSE_SLACK,
            Holder::Finger(_) => FINGER_SLACK,
        };
        let moved = depth - self.start;
        if !self.is_moving {
            if moved.abs() < slack {
                return;
            }
            self.is_moving = true;
            // 引き始めた瞬間に、境目の分だけ飛ばないようにする。
            self.start += slack * moved.signum();
        }
        let travel = (depth - self.start).as_f32();
        let step = STEP as f32;
        self.to = match travel.abs() < step {
            // 半端な厚さを、少し動かしただけで丸めない。
            true => self.from,
            false => {
                let wanted = (self.from as f32 + travel) / step;
                let snapped = wanted.round().max(0.) as u32 * STEP;
                snapped.clamp(*self.limits.start(), *self.limits.end())
            }
        };
    }

    /// 離したときに変える厚さ。変えないなら `None`。
    pub fn result(&self) -> Option<u32> {
        (self.to != self.from).then_some(self.to)
    }
}

/// `edge` に付いた `dock` の、画面の端の側の縁から `position` までの長さ。
///
/// 引き始めるとウィンドウが広がり、位置の原点が動くことがある。端から測れば、変わらない。
pub fn depth(dock: Bounds<Pixels>, edge: Edge, position: Point<Pixels>) -> Pixels {
    match edge {
        Edge::Bottom => dock.bottom() - position.y,
        Edge::Top => position.y - dock.top(),
        Edge::Left => position.x - dock.left(),
        Edge::Right => dock.right() - position.x,
    }
}

/// マウスで引ける所。タイルのない、縁の余白だけ。
pub fn grip(dock: Bounds<Pixels>, edge: Edge) -> Bounds<Pixels> {
    inner_band(dock, edge, MARGIN)
}

/// 指で押さえられる所。
pub fn touch_grip(dock: Bounds<Pixels>, edge: Edge) -> Bounds<Pixels> {
    inner_band(dock, edge, REACH)
}

/// `edge` に付いた `dock` の、内側の縁から `depth` の帯。
fn inner_band(dock: Bounds<Pixels>, edge: Edge, depth: Pixels) -> Bounds<Pixels> {
    let mut band = dock;
    match edge {
        Edge::Bottom | Edge::Top => band.size.height = depth.min(dock.size.height),
        Edge::Left | Edge::Right => band.size.width = depth.min(dock.size.width),
    }
    match edge {
        Edge::Bottom | Edge::Right => {}
        Edge::Top => band.origin.y = dock.bottom() - band.size.height,
        Edge::Left => band.origin.x = dock.right() - band.size.width,
    }
    band
}

/// 引いている間に、画面に重ねるもの。
#[derive(Debug, PartialEq)]
struct Guide {
    /// 離したあとのドックの場所。
    dock: Bounds<Pixels>,
    line: Bounds<Pixels>,
    label: Bounds<Pixels>,
}

impl Guide {
    /// `dock` を、厚さ `thickness` にしたとき。札は、大きさが `window` のウィンドウからはみ出さない。
    fn new(dock: Bounds<Pixels>, edge: Edge, thickness: u32, window: Size<Pixels>) -> Self {
        let thickness = px(thickness as f32);
        let mut new = dock;
        match edge {
            Edge::Bottom | Edge::Top => new.size.height = thickness,
            Edge::Left | Edge::Right => new.size.width = thickness,
        }
        match edge {
            Edge::Top | Edge::Left => {}
            Edge::Bottom => new.origin.y = dock.bottom() - thickness,
            Edge::Right => new.origin.x = dock.right() - thickness,
        }
        let line = inner_band(new, edge, LINE);
        let middle = line.center() - point(LABEL.width / 2., LABEL.height / 2.);
        let label = match edge {
            Edge::Bottom => point(middle.x, line.top() - AWAY - LABEL.height),
            Edge::Top => point(middle.x, line.bottom() + AWAY),
            Edge::Left => point(line.right() + AWAY, middle.y),
            Edge::Right => point(line.left() - AWAY - LABEL.width, middle.y),
        };
        let most = window - LABEL;
        let inside = |at: Pixels, most: Pixels| at.min(most).max(Pixels::ZERO);
        let label = point(inside(label.x, most.width), inside(label.y, most.height));
        Self {
            dock: new,
            line,
            label: Bounds::new(label, LABEL),
        }
    }
}

/// 目安の線と、厚さを書いた札。
pub fn guide(
    dock: Bounds<Pixels>,
    edge: Edge,
    thickness: u32,
    window: Size<Pixels>,
    theme: &Theme,
) -> Div {
    let guide = Guide::new(dock, edge, thickness, window);
    let veil = Rgba {
        a: 0.2,
        ..theme.accent
    };
    div()
        .absolute()
        .size_full()
        .child(placed(guide.dock).bg(veil))
        .child(placed(guide.line).bg(theme.accent))
        .child(
            placed(guide.label)
                .rounded(theme.radius)
                .bg(theme.accent)
                .text_color(theme.on_accent)
                .text_size(px(24.))
                .font_weight(theme.strong)
                .child(text::notice::thickness(thickness)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDGES: [Edge; 4] = [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right];
    const WINDOW: Size<Pixels> = size(px(1920.), px(1200.));

    fn dock(edge: Edge) -> Bounds<Pixels> {
        let at =
            |x, y, width, height| Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
        match edge {
            Edge::Bottom => at(0., 960., 1920., 240.),
            Edge::Top => at(0., 0., 1920., 240.),
            Edge::Left => at(0., 0., 240., 1200.),
            Edge::Right => at(1680., 0., 240., 1200.),
        }
    }

    /// ドックから離れる向きに、`length` だけ進んだ位置。
    fn outward(edge: Edge, from: Point<Pixels>, length: f32) -> Point<Pixels> {
        from + match edge {
            Edge::Bottom => point(px(0.), px(-length)),
            Edge::Top => point(px(0.), px(length)),
            Edge::Left => point(px(length), px(0.)),
            Edge::Right => point(px(-length), px(0.)),
        }
    }

    #[test]
    fn pulling_away_from_the_dock_makes_it_thicker_on_every_edge() {
        for edge in EDGES {
            let start = grip(dock(edge), edge).center();
            // ドックの帯だけのウィンドウで持つと、引いている間に、原点が動く。
            let strip = Bounds::new(Point::default(), dock(edge).size);
            let held = depth(strip, edge, start - dock(edge).origin);
            let mut resize = Resize::new(Holder::Mouse, held, 240, 172..=600);
            // 初めの 2 px は数えない。
            for (length, expected) in [
                (1., 240),
                (62., 300),
                (63., 300),
                (-46., 192),
                (-500., 172),
                (900., 600),
                (2., 240),
            ] {
                resize.follow(depth(dock(edge), edge, outward(edge, start, length)));
                assert_eq!(resize.to, expected, "{edge:?} {length}");
            }
        }
    }

    #[test]
    fn odd_thickness_stays_until_the_edge_really_moves() {
        let mut resize = Resize::new(Holder::Mouse, px(270.), 275, 172..=600);
        resize.follow(px(275.));
        assert_eq!(resize.result(), None);
        resize.follow(px(277.));
        assert_eq!(resize.result(), Some(280));
    }

    #[test]
    fn finger_that_only_rolls_does_not_pull_the_edge() {
        let finger = Holder::Finger(TouchId(1));
        let mut resize = Resize::new(finger, px(230.), 240, 172..=600);
        for depth in [239., 221., 230.] {
            resize.follow(px(depth));
            assert!(!resize.is_moving && resize.result().is_none(), "{depth}");
        }
        resize.follow(px(218.));
        assert!(resize.is_moving);
        assert_eq!(resize.result(), None, "境目を越えただけ");
        resize.follow(px(198.));
        assert_eq!(resize.result(), Some(220));
    }

    #[test]
    fn edge_is_held_only_on_the_side_away_from_the_screen_border() {
        for edge in EDGES {
            let dock = dock(edge);
            let inner = outward(edge, dock.center(), 120.);
            for (depth, by_mouse, by_finger) in [
                (1., true, true),
                (15., true, true),
                (20., false, true),
                (30., false, false),
                (235., false, false),
            ] {
                let at = outward(edge, inner, -depth);
                assert_eq!(grip(dock, edge).contains(&at), by_mouse, "{edge:?} {depth}");
                let found = touch_grip(dock, edge).contains(&at);
                assert_eq!(found, by_finger, "{edge:?} {depth}");
            }
        }
    }

    #[test]
    fn guide_shows_where_the_dock_will_be() {
        for edge in EDGES {
            let dock = dock(edge);
            for thickness in [172, 240, 600] {
                let guide = Guide::new(dock, edge, thickness, WINDOW);
                let depth = match edge {
                    Edge::Bottom | Edge::Top => guide.dock.size.height,
                    Edge::Left | Edge::Right => guide.dock.size.width,
                };
                assert_eq!(depth, px(thickness as f32));
                // 画面の端は動かない。
                let outer = outward(edge, dock.center(), -119.);
                assert!(guide.dock.contains(&outer), "{edge:?} {guide:?}");
                assert!(guide.dock.contains(&guide.line.center()));
                assert!(!guide.label.intersects(&guide.line), "{edge:?} {guide:?}");
            }
            // ドックの帯だけのウィンドウでも、札は中に残る。
            let strip = Bounds::new(Point::default(), dock.size);
            let label = Guide::new(strip, edge, 240, dock.size).label;
            assert!(label.left() >= px(0.) && label.top() >= px(0.));
            assert!(label.right() <= dock.size.width && label.bottom() <= dock.size.height);
        }
    }
}
