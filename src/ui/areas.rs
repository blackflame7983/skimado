//! ウィンドウの中での、ドックとダッシュボードの場所。

use gpui::{Bounds, Pixels, Size, point, px, size};

use crate::config::Edge;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Areas {
    pub dock: Bounds<Pixels>,
    /// 開き終わったときの場所。設定にダッシュボードがなければ `None`。
    pub dashboard: Option<Bounds<Pixels>>,
}

impl Areas {
    /// 大きさが `window` のウィンドウを、`edge` に付けた厚さ `thickness` のドックと、残りに分ける。
    pub fn split(window: Size<Pixels>, edge: Edge, thickness: Pixels) -> Self {
        let depth = match edge {
            Edge::Bottom | Edge::Top => window.height,
            Edge::Left | Edge::Right => window.width,
        };
        // `edge` と向かいの辺を両端とする方向の、`start` から `end` まで。
        let band = |start: Pixels, end: Pixels| match edge {
            Edge::Bottom | Edge::Top => {
                Bounds::new(point(px(0.), start), size(window.width, end - start))
            }
            Edge::Left | Edge::Right => {
                Bounds::new(point(start, px(0.)), size(end - start, window.height))
            }
        };
        let rest = depth - thickness;
        // 倍率で割った端数で、帯だけのウィンドウなのに、見えない隙間ができることがある。
        if rest < px(1.) {
            return Self {
                dock: band(px(0.), depth),
                dashboard: None,
            };
        }
        let (dock, dashboard) = match edge {
            Edge::Bottom | Edge::Right => (band(rest, depth), band(px(0.), rest)),
            Edge::Top | Edge::Left => (band(px(0.), thickness), band(thickness, depth)),
        };
        Self {
            dock,
            dashboard: Some(dashboard),
        }
    }
}

/// ドックの縁から滑り出す、ダッシュボードの板。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Panel {
    /// ウィンドウの中で、板が見えている所。いつもドックの縁から始まるので、背景で埋めれば、
    /// 行き過ぎて弾む間も、ドックとの間に隙間ができない。
    pub visible: Bounds<Pixels>,
    /// `visible` の左上から数えた、ページの場所。
    pub page: Bounds<Pixels>,
}

impl Panel {
    /// `area` に開く板を、`edge` に付いたドックの縁から、`position` の割合だけ出す。
    pub fn new(area: Bounds<Pixels>, edge: Edge, position: f32, scale: f32) -> Self {
        let depth = match edge {
            Edge::Bottom | Edge::Top => area.size.height,
            Edge::Left | Edge::Right => area.size.width,
        };
        // 物理ピクセルに丸める。端数を残すと、GPUI が同じ文字の絵を、横のずれごとに作る。
        let out = px((depth * position * scale).as_f32().round() / scale);
        let seen = out.clamp(px(0.), depth);
        let (start, end) = (area.origin, area.bottom_right());
        let (origin, size, page) = match edge {
            Edge::Bottom => (
                point(start.x, end.y - seen),
                size(area.size.width, seen),
                point(px(0.), seen - out),
            ),
            Edge::Top => (
                start,
                size(area.size.width, seen),
                point(px(0.), out - depth),
            ),
            Edge::Left => (
                start,
                size(seen, area.size.height),
                point(out - depth, px(0.)),
            ),
            Edge::Right => (
                point(end.x - seen, start.y),
                size(seen, area.size.height),
                point(seen - out, px(0.)),
            ),
        };
        Self {
            visible: Bounds::new(origin, size),
            page: Bounds::new(page, area.size),
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::Point;

    use super::*;

    const SCREEN: Size<Pixels> = size(px(1920.), px(1200.));

    fn bounds([x, y, width, height]: [f32; 4]) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    #[test]
    fn dock_keeps_its_edge_and_the_dashboard_takes_the_rest() {
        for (edge, dock, dashboard) in [
            (Edge::Bottom, [0., 960., 1920., 240.], [0., 0., 1920., 960.]),
            (Edge::Top, [0., 0., 1920., 240.], [0., 240., 1920., 960.]),
            (Edge::Left, [0., 0., 240., 1200.], [240., 0., 1680., 1200.]),
            (
                Edge::Right,
                [1680., 0., 240., 1200.],
                [0., 0., 1680., 1200.],
            ),
        ] {
            let areas = Areas::split(SCREEN, edge, px(240.));
            assert_eq!(areas.dock, bounds(dock), "{edge:?}");
            assert_eq!(areas.dashboard, Some(bounds(dashboard)), "{edge:?}");
        }
    }

    /// 倍率 150% の 1920×1200。
    #[test]
    fn scaled_dock_stays_240_px_thick() {
        let screen = SCREEN.map(|side| side / 1.5);
        let areas = Areas::split(screen, Edge::Bottom, px(360.) / 1.5);
        assert_eq!(areas.dock, bounds([0., 560., 1280., 240.]));
        assert_eq!(areas.dashboard, Some(bounds([0., 0., 1280., 560.])));
    }

    #[test]
    fn panel_slides_out_of_the_dock_and_leaves_no_gap() {
        const EDGES: [Edge; 4] = [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right];
        for edge in EDGES {
            let area = Areas::split(SCREEN, edge, px(240.)).dashboard.unwrap();
            let along = |point: Point<Pixels>| match edge {
                Edge::Bottom | Edge::Top => point.y,
                Edge::Left | Edge::Right => point.x,
            };
            let depth = along(area.size.into());
            for position in [0., 0.25, 0.5, 1., 1.046] {
                let panel = Panel::new(area, edge, position, 1.);
                let page = panel.visible.origin + panel.page.origin - area.origin;
                // ページは、ドックから離れる向きに、出た分だけ進んでいる。
                let left = match edge {
                    Edge::Bottom | Edge::Right => along(page),
                    Edge::Top | Edge::Left => -along(page),
                };
                assert_eq!(
                    left,
                    (depth * (1. - position)).round(),
                    "{edge:?} {position}"
                );
                assert_eq!(panel.page.size, area.size);

                let (visible, seen) = (panel.visible, (depth * position).min(depth));
                assert_eq!(
                    along(visible.size.into()),
                    seen.round(),
                    "{edge:?} {position}"
                );
                let dock_side = match edge {
                    Edge::Bottom | Edge::Right => (visible.bottom_right(), area.bottom_right()),
                    Edge::Top | Edge::Left => (visible.origin, area.origin),
                };
                assert_eq!(dock_side.0, dock_side.1, "{edge:?} {position}");
            }
            let open = Panel::new(area, edge, 1., 1.);
            assert_eq!(open.visible, area);
            assert_eq!(open.page.origin, Point::default());
        }
    }

    /// 倍率 150%。
    #[test]
    fn panel_moves_by_whole_physical_pixels() {
        let area = bounds([0., 0., 1280., 560.]);
        for step in 0..=100 {
            let panel = Panel::new(area, Edge::Bottom, step as f32 / 100., 1.5);
            let height = panel.visible.size.height.as_f32() * 1.5;
            assert!((height - height.round()).abs() < 1e-3, "{height}");
        }
    }

    #[test]
    fn dock_fills_the_window_without_a_dashboard() {
        for (edge, window) in [
            (Edge::Bottom, size(px(1920.), px(172.8))),
            (Edge::Right, size(px(172.8), px(1200.))),
        ] {
            for thickness in [172.8, 172.79, 400.] {
                let areas = Areas::split(window, edge, px(thickness));
                assert_eq!(areas.dock, Bounds::new(point(px(0.), px(0.)), window));
                assert_eq!(areas.dashboard, None, "{edge:?} {thickness}");
            }
        }
    }
}
