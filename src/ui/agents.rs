//! AI エージェントのタイル。

use std::time::{Instant, SystemTime};

use gpui::{
    Bounds, Context, Div, InteractiveElement as _, ObjectFit, ParentElement as _, Pixels, Point,
    ScrollDelta, ScrollEvent, ScrollSource, Size, Stateful, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, img, prelude::FluentBuilder as _,
};

use super::{
    deck::{Control, Deck, TileId},
    icons::{IconImage, snap},
    motion::Motion,
    press::Piece,
    tile,
};
use crate::{
    action,
    config::{Animation, Kind, Widget},
    plugin::agents::{Agent, Feed},
    text,
    theme::Theme,
    widgets::{
        agents::{self, Layout, Options},
        live::Values,
        part::{self, Part, placed},
    },
};

/// 指が触れ始めた一覧。
pub struct List {
    tile: TileId,
    /// いちばん先まで送ったときに、上に来る行。
    last: usize,
    /// 次の行までの長さ。
    step: Pixels,
}

impl Deck {
    /// 大きさが `area` の今のページの、`position` にある、送れる一覧。
    pub fn list_at(
        &self,
        position: Point<Pixels>,
        area: Size<Pixels>,
        values: &Values,
    ) -> Option<List> {
        let page = self.pages().get(self.page());
        let index = tile::at(position, page, area, self.theme().tile_gap)?;
        let tile = &page.tiles[index];
        if !matches!(tile.widget, Widget::Agents { .. }) {
            return None;
        }
        let bounds = tile::bounds(tile.place, page.grid, area, self.theme().tile_gap);
        match Layout::fit(bounds.size, values.agents.len(), self.theme()) {
            Layout::Rows(rows) if rows.last() > 0 => Some(List {
                tile: TileId::new(self.page(), index),
                last: rows.last(),
                step: rows.step(),
            }),
            _ => None,
        }
    }

    /// `list` を、触れ始めてから `travel` 進んだ所まで送る。離したら、`speed` は離れたときの速さ。
    pub fn scroll(
        &mut self,
        list: &List,
        travel: Pixels,
        speed: Option<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let motion = self.scrolls.entry(list.tile).or_default();
        if !motion.is_held() {
            motion.grab(motion.target(), list.last, list.step);
        }
        motion.drag(travel);
        if let Some(speed) = speed {
            motion.throw(speed, Instant::now());
        }
        cx.notify();
    }

    /// `id` の一覧が、何行送られているか。
    pub(super) fn scrolled(&self, id: TileId) -> f32 {
        self.scrolls.get(&id).map_or(0., Motion::position)
    }

    /// マウスのホイールで送る。1目盛りで1行。
    fn wheel(
        &mut self,
        id: TileId,
        rows: (usize, Pixels),
        event: &ScrollEvent,
        cx: &mut Context<Self>,
    ) {
        // 指の動きは、`DockView` が追っている。
        if event.source == ScrollSource::Touch {
            return;
        }
        let (last, step) = rows;
        let moved = match event.delta {
            ScrollDelta::Lines(lines) if lines.y == 0. => return,
            ScrollDelta::Lines(lines) => -lines.y.signum(),
            // 細かく動くホイールは、1行の長さになるまでためる。
            ScrollDelta::Pixels(moved) => {
                let rest = self.wheel_rest - moved.y / step;
                self.wheel_rest = rest.fract();
                rest.trunc()
            }
        };
        // 上下に回した分は、ページを変えるのに使わせない。
        cx.stop_propagation();
        let motion = self.scrolls.entry(id).or_default();
        let target = (motion.target() as f32 + moved).clamp(0., last as f32) as usize;
        motion.turn(target, Animation::Slide);
        cx.notify();
    }

    pub(super) fn agents(
        &mut self,
        id: TileId,
        replies: bool,
        bounds: Bounds<Pixels>,
        values: &Values,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let frame = self.frame(id, bounds, theme);
        let inner = part::inner(bounds.size, theme);
        if let Some(message) = self.failure(id) {
            let parts = part::note(&[message], inner, theme);
            return frame.children(parts.into_iter().map(Part::draw));
        }
        if values.agents.is_empty() {
            let parts = match values.agents_feed {
                Feed::Off => part::setup(Kind::Agents, &text::agents::off(), inner, theme),
                Feed::Loading => part::note(&text::agents::loading(), inner, theme),
                Feed::Ready => part::note(&text::agents::nothing(), inner, theme),
                Feed::Failed => part::note(&text::agents::failed(), inner, theme),
            };
            return frame.children(parts.into_iter().map(Part::draw));
        }
        let rows = match Layout::fit(bounds.size, values.agents.len(), theme) {
            Layout::Count => {
                let parts = agents::count_parts(&values.agents, bounds.size, theme);
                return frame.children(parts.into_iter().map(Part::draw));
            }
            Layout::Rows(rows) => rows,
        };
        // 一覧が短くなったら、空いた所を見せない。
        if let Some(motion) = self.scrolls.get_mut(&id)
            && motion.target() > rows.last()
        {
            *motion = Motion::at(rows.last());
        }
        let scroll = self.scrolled(id);
        let now = SystemTime::now();
        let shown: Vec<_> = rows
            .shown(scroll)
            .map(|index| {
                let agent = &values.agents[index];
                let place = rows.row(index, scroll);
                let options = Options { replies };
                let parts = agents::row_parts(agent, place.size, now, options, theme);
                let mut parts: Vec<_> = parts.into_iter().map(Part::draw).collect();
                for mark in agents::marks(agent, place.size, theme) {
                    parts.extend(mark.ring.map(Part::draw));
                    parts.extend(self.mark(mark.name, mark.place, values, theme, cx));
                }
                self.agent(id, agent, place, parts, theme, cx)
            })
            .collect();
        let (reach, mark) = ((rows.last(), rows.step()), rows.mark(scroll, theme));
        let list = placed(rows.area)
            .id("list")
            .overflow_hidden()
            .children(shown)
            .children(mark.map(Part::draw))
            .when(reach.0 > 0, |list| {
                list.on_scroll(
                    cx.listener(move |deck, event, _, cx| deck.wheel(id, reach, event, cx)),
                )
            });
        frame.child(list)
    }

    /// AI の製品か、それを動かすアプリの、`place` に置く印。アイコンがなければ、頭文字にする。
    pub(super) fn mark(
        &mut self,
        name: &str,
        place: Bounds<Pixels>,
        values: &Values,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Vec<Div> {
        let app = values.brands.get(name);
        match app.and_then(|app| self.brand(app, place, theme, cx)) {
            Some(icon) => vec![icon],
            None => agents::initial(name, place, theme).map(Part::draw).into(),
        }
    }

    /// `place` に置いたアイコン。`app` は、アイコンを取り出すアプリ。読めなければ `None`。
    fn brand(
        &mut self,
        app: &str,
        place: Bounds<Pixels>,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let (pixels, whole) = snap(place.size.width, self.icons.scale());
        let (image, color) = match self.icons.get(app, pixels, cx) {
            IconImage::Loading { .. } => return Some(placed(place)),
            IconImage::Unavailable => return None,
            IconImage::Ready { image, color, .. } => (image.clone(), *color),
        };
        // 白いアイコンが白いタイルに溶けるようなら、台を敷いて、その分小さくする。
        let is_hidden = color.is_some_and(|color| theme.hides(color));
        let side = if is_hidden { whole * 0.84 } else { whole };
        let picture = img(image).size(side).object_fit(ObjectFit::Contain);
        let place = placed(place).when(is_hidden, |place| {
            let [bright, _] = theme.plate(color);
            place.rounded(whole * 0.22).bg(bright)
        });
        Some(place.child(picture))
    }

    /// `place` は、一覧の左上から数えた、行の場所。
    fn agent(
        &self,
        id: TileId,
        agent: &Agent,
        place: Bounds<Pixels>,
        parts: Vec<Div>,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        // マウスで押している間に並びが変わっても、押した行だけが動くように、番号では覚えない。
        let row = placed(place)
            .id(("agent", agent.key()))
            .rounded(theme.inner_radius)
            .children(parts);
        let Some(target) = agent.opens.clone() else {
            return row;
        };
        let agent = agent.clone();
        self.pressable(row, id, Some(Piece::Agent(agent.key())), theme)
            .on_click(cx.listener(move |deck, _, _, cx| {
                // 手前に出すのは、最後の入力を受けたプロセスでないとできない。
                let launched = action::launch(target.clone(), Vec::new(), deck.events(), cx);
                Self::report(id, launched, cx);
                cx.emit(Control::Open(agent.clone()));
            }))
    }
}
