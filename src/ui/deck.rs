//! 設定から作る、ページとタイルの画面。

use std::{
    collections::HashMap,
    ops::RangeInclusive,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use async_channel::Sender;
use gpui::{
    AnyElement, Background, Bounds, Context, Div, Edges, EventEmitter, InteractiveElement as _,
    IntoElement, MouseButton, ObjectFit, ParentElement as _, Pixels, PlatformInput, Point,
    SharedString, Size, Stateful, StatefulInteractiveElement as _, Styled as _, StyledImage as _,
    Task, TouchEvent, TouchId, TouchPhase, Window, div, img, linear_color_stop, linear_gradient,
    point, prelude::FluentBuilder as _, px, relative,
};

use super::{
    backdrop::{Behind, Panes},
    icons::{HasIcons, IconImage, Icons, snap},
    material,
    motion::{Motion, Progress},
    pictures::{self, HasPictures, Pictures},
    press::{Piece, Press, Target},
    swipe::Axis,
    tile::{self, Contents, MARGIN, glyph},
};
use crate::{
    action,
    app::AppEvent,
    config::{
        Action, Animation, Button, Edge, Kind, Material, PageId, Pages, Picture, Tile, Widget,
    },
    platform::{
        media::{MediaCommand, NowPlaying},
        volume::Line,
    },
    plugin::agents::Agent,
    text,
    theme::Theme,
    widgets::{
        self, agents,
        live::{Dial, Needs, Values},
        media::{Layout, Player, Track},
        part::{self, Align, Part, placed},
        playhead::clock,
        timer, volume,
    },
};

/// ページの位置を示す点。
const DOT_SIZE: Pixels = px(6.);
const DOT_GAP: Pixels = px(8.);

/// 再生中のアプリのアイコンを取り出せないときに出す、音符。
const MUSIC: char = '\u{EC4F}';
/// 曲の絵の代わりに置くアイコンの、台に対する大きさ。
const ICON_SHARE: f32 = 0.57;

/// タップしたところの色を、指が離れたあとも残す時間。
///
/// 実際の指では、画面の左右の端の近くをタップすると、触れた通知と離れた通知がほぼ同時に届く。
/// 残さないと、押した色が一度も描かれない。
const TAP_TIME: Duration = Duration::from_millis(150);

/// 失敗の文を出しておく時間。
const FAILURE_TIME: Duration = Duration::from_secs(4);

/// ドックかダッシュボードの中身。
///
/// 設定のページが変わるたびに作り直す。前の画面で始めた処理の結果は、新しい画面には届かない。
pub struct Deck {
    pages: Arc<Pages>,
    /// ページの動き。今のページは、その向かう先。
    pub(super) slide: Motion,
    player: Player,
    theme: Theme,
    events: Sender<AppEvent>,
    /// GPUI は指を離すまで何も知らせないので、押下表示のために自前で持つ。
    press: Press,
    /// GPUI に渡している指の通知から、マウスの通知が作られているところか。
    pub(super) is_finger: bool,
    /// 押したまま動かしているマウスが、払っているか。
    pub(super) is_dragged: bool,
    tapped: Option<Tapped>,
    failures: HashMap<TileId, Failure>,
    /// 一覧を送った行の数。
    pub(super) scrolls: HashMap<TileId, Motion>,
    /// ホイールで送り残した分。1行を 1 とする。
    pub(super) wheel_rest: f32,
    pub(super) icons: Icons,
    pub(super) pictures: Pictures,
    /// ガラスのタイルに敷く絵。
    panes: Panes,
}

/// 画面が受け取った操作のうち、画面の外の値を変えるもの。
pub enum Control {
    /// 消音のボタンが押された。
    Mute(Line),
    Timer(timer::Command),
    /// エージェントの行が押された。
    Open(Agent),
}

impl EventEmitter<Control> for Deck {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct TileId {
    page: PageId,
    /// ページの中での番号。
    pub(super) index: usize,
}

/// 今のページで、最後にタップしたところ。
struct Tapped {
    target: Target,
    _expiry: Task<()>,
}

struct Failure {
    message: &'static str,
    _expiry: Task<()>,
}

impl TileId {
    pub(super) fn new(page: PageId, index: usize) -> Self {
        Self { page, index }
    }
}

impl HasIcons for Deck {
    fn icons(&mut self) -> &mut Icons {
        &mut self.icons
    }
}

impl HasPictures for Deck {
    fn pictures(&mut self) -> &mut Pictures {
        &mut self.pictures
    }

    fn shows_picture(&self, picture: &Picture) -> bool {
        self.pictures.is_awake
            && shown(self.slide.position(), self.pages.last())
                .any(|index| self.pages.get(self.pages.id(index)).shows_files_of(picture))
    }
}

impl Deck {
    pub fn new(
        pages: Arc<Pages>,
        page: PageId,
        player: Player,
        theme: Theme,
        events: Sender<AppEvent>,
        (icons, pictures): (Icons, Pictures),
    ) -> Self {
        Self {
            // 読み込み直す前の `page` は、もうないかもしれない。
            slide: Motion::at(pages.id(page.index()).index()),
            pages,
            player,
            theme,
            events,
            press: Press::default(),
            is_finger: false,
            is_dragged: false,
            tapped: None,
            failures: HashMap::new(),
            scrolls: HashMap::new(),
            wheel_rest: 0.,
            icons,
            pictures,
            panes: Panes::default(),
        }
    }

    /// 読み終わった絵を、作り直す画面に渡す。
    pub fn hand_over(&mut self) -> (Icons, Pictures) {
        (self.icons.hand_over(), self.pictures.hand_over())
    }

    pub fn pages(&self) -> &Arc<Pages> {
        &self.pages
    }

    pub(super) fn theme(&self) -> &Theme {
        &self.theme
    }

    pub(super) fn events(&self) -> Sender<AppEvent> {
        self.events.clone()
    }

    /// ページと一覧を、今描くコマまで動かす。まだ動いていれば `true`。
    pub fn advance(&mut self, now: Instant) -> bool {
        let mut is_moving = self.slide.advance(now) == Progress::Moving;
        for motion in self.scrolls.values_mut() {
            is_moving |= motion.advance(now) == Progress::Moving;
        }
        is_moving
    }

    /// 一覧を、指で送っているか。
    pub fn is_scrolling(&self) -> bool {
        self.scrolls.values().any(Motion::is_held)
    }

    /// 今のページ。動いている間は、止まる先のページ。
    pub fn page(&self) -> PageId {
        self.pages.id(self.slide.target())
    }

    pub fn has_other_pages(&self) -> bool {
        self.pages.last() > 0
    }

    /// 見えているタイルが使う値の種類を、`needs` に加える。
    pub fn add_needs(&self, needs: &mut Needs) {
        for index in shown(self.slide.position(), self.pages.last()) {
            for tile in &self.pages.get(self.pages.id(index)).tiles {
                match &tile.widget {
                    Widget::View(view) => widgets::add_needs(view, needs),
                    Widget::Volume | Widget::Microphone => needs.sound = true,
                    Widget::Brightness => needs.brightness = true,
                    Widget::Timer(_) => needs.timer = true,
                    Widget::Agents { .. } => {
                        needs.time = true;
                        needs.agents = true;
                    }
                    Widget::Button(_) | Widget::Media { .. } | Widget::Picture(_) => {}
                }
            }
        }
    }

    /// 今のページの次。最後のページなら、最初に戻る。
    fn next_page(&self) -> PageId {
        // ない番号なら、最初のページになる。
        self.pages.id(self.page().index() + 1)
    }

    /// `index` 番目のページへ、滑らせて変える。
    pub fn slide_to(&mut self, index: usize, cx: &mut Context<Self>) {
        self.slide.turn(index, Animation::Slide);
        self.tapped = None;
        cx.notify();
    }

    /// 前のページか、次のページへ、滑らせて変える。端より先へは進まない。
    pub fn slide_by(&mut self, pages: isize, cx: &mut Context<Self>) {
        self.slide_to(self.beside(pages), cx);
    }

    /// 今のページから `pages` 進んだページの番号。
    fn beside(&self, pages: isize) -> usize {
        let index = self.slide.target().saturating_add_signed(pages);
        index.min(self.pages.last())
    }

    /// ページを指で払う。`length` は、ページが並ぶ向きの、画面の長さ。
    pub fn drag(&mut self, travel: Pixels, length: Pixels, cx: &mut Context<Self>) {
        if !self.slide.is_held() {
            let page = self.slide.target();
            self.slide.grab(page, self.pages.last(), length);
        }
        self.slide.drag(travel);
        cx.notify();
    }

    /// 払っていた指が離れたので、止まるページを決める。
    pub fn release(&mut self, speed: Pixels, now: Instant, cx: &mut Context<Self>) {
        self.slide.release(speed, Animation::Slide, now);
        self.tapped = None;
        cx.notify();
    }

    pub fn set_player(&mut self, player: Player, cx: &mut Context<Self>) {
        self.player = player;
        cx.notify();
    }

    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// 指の通知を押下表示に反映し、GPUI に渡す。アクションは GPUI の `on_click` が動かす。
    ///
    /// `area` は、ウィンドウの中での自分の場所。
    pub fn touch(
        &mut self,
        touch: TouchEvent,
        primary: bool,
        area: Bounds<Pixels>,
        values: &Values,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pressed = self.press.target();
        let Some(mut touch) = self.feel(touch, primary, area, values) else {
            return;
        };
        if self.press.target() != pressed {
            cx.notify();
        }
        if touch.phase == TouchPhase::Ended {
            self.tapped = pressed.map(|target| Tapped {
                target,
                _expiry: Self::after(TAP_TIME, cx, |deck| deck.tapped = None),
            });
        }
        // 追う指は1本なので、番号をそろえる。前の指の終わりが届いていなくても、中断できる。
        touch.id = TouchId::default();
        // on_click が Deck を更新するので、ここから戻ったあとに渡す。
        let deck = cx.entity();
        window.defer(cx, move |window, cx| {
            deck.update(cx, |deck, _| deck.is_finger = true);
            if touch.phase == TouchPhase::Started {
                let cancel = TouchEvent {
                    phase: TouchPhase::Cancelled,
                    ..touch.clone()
                };
                window.dispatch_event(PlatformInput::Touch(cancel), cx);
            }
            window.dispatch_event(PlatformInput::Touch(touch), cx);
            deck.update(cx, |deck, _| deck.is_finger = false);
        });
    }

    /// 指の通知を、今のページの押下表示に反映する。戻り値は `Press::update` と同じ。
    fn feel(
        &mut self,
        touch: TouchEvent,
        primary: bool,
        area: Bounds<Pixels>,
        values: &Values,
    ) -> Option<TouchEvent> {
        let origin = self.press.origin(&touch);
        let target = self.target(origin - area.origin, area.size, values);
        self.press.update(touch, primary, target)
    }

    /// 追っている指があるか。ページを払っている指も含む。
    pub fn is_touched(&self) -> bool {
        self.press.is_active() || self.slide.is_held() || self.is_scrolling()
    }

    /// 大きさが `area` の今のページの、`position` にある、押せるところ。
    fn target(
        &self,
        position: Point<Pixels>,
        area: Size<Pixels>,
        values: &Values,
    ) -> Option<Target> {
        let page = self.pages.get(self.page());
        let index = tile::at(position, page, area, self.theme.tile_gap)?;
        let tile = &page.tiles[index];
        let bounds = tile::bounds(tile.place, page.grid, area, self.theme.tile_gap);
        if widgets::needs_setup(&tile.widget, values).is_some() {
            return Some(Target {
                tile: index,
                piece: None,
            });
        }
        let piece = match &tile.widget {
            Widget::Button(Button {
                action: Some(_), ..
            }) => None,
            Widget::Picture(picture) if self.pictures.can_turn(picture) => None,
            Widget::Button(_) | Widget::Picture(_) | Widget::View(_) | Widget::Brightness => {
                return None;
            }
            &Widget::Media { artwork } => {
                let has_artwork = artwork && self.player.now().is_some();
                let layout = Layout::fit(bounds.size, has_artwork, &self.theme);
                let command = layout.at(position - bounds.origin);
                Some(Piece::Media(
                    command.filter(|&command| self.player.can(command))?,
                ))
            }
            Widget::Timer(minutes) => {
                let layout = timer::Layout::fit(bounds.size, &values.timer, minutes, &self.theme);
                Some(Piece::Timer(layout.at(position - bounds.origin)?))
            }
            Widget::Agents { .. } => {
                let layout = agents::Layout::fit(bounds.size, values.agents.len(), &self.theme);
                let agents::Layout::Rows(rows) = layout else {
                    return None;
                };
                let scroll = self.scrolled(TileId::new(self.page(), index));
                let row = rows.at(position - bounds.origin, scroll)?;
                // 開く手段のない行は、押せない。
                let agent = values.agents.get(row)?;
                agent.opens.as_ref()?;
                Some(Piece::Agent(agent.key()))
            }
            Widget::Microphone => {
                values.sound.microphone?;
                Some(Piece::Mute(0))
            }
            Widget::Volume if values.sound.master.is_none() => return None,
            Widget::Volume => {
                let lines = volume::count(&values.sound);
                let layout = volume::Layout::fit(bounds.size, lines, &self.theme);
                let line = layout.icon_at(position - bounds.origin, bounds.size)?;
                Some(Piece::Mute(line))
            }
        };
        Some(Target { tile: index, piece })
    }

    /// 大きさが `area` の今のページの、`position` にある、音量か明るさの帯。変える相手と、幅。
    pub fn slider_at(
        &self,
        position: Point<Pixels>,
        area: Size<Pixels>,
        values: &Values,
    ) -> Option<(Dial, Pixels)> {
        let page = self.pages.get(self.page());
        let index = tile::at(position, page, area, self.theme.tile_gap)?;
        let tile = &page.tiles[index];
        let bounds = tile::bounds(tile.place, page.grid, area, self.theme.tile_gap);
        match tile.widget {
            Widget::Microphone => {
                // オフの間は、払う操作にする。ページをめくる指で、音が入らないようにする。
                let volume = values.sound.microphone?;
                (!volume.is_muted).then_some((Dial::Volume(Line::Microphone), bounds.size.width))
            }
            Widget::Volume => {
                let entries = volume::entries(&values.sound);
                // 出力先がなければ、帯もない。
                entries.first()?;
                let (index, width) = volume::Layout::fit(bounds.size, entries.len(), &self.theme)
                    .bar_at(position - bounds.origin, bounds.size)?;
                let line = entries.into_iter().nth(index)?.line;
                Some((Dial::Volume(line), width))
            }
            Widget::Brightness => {
                let screens = values.screens.as_deref()?;
                // 変えられるモニターがなければ、帯もない。
                screens.first()?;
                let (index, width) = volume::Layout::rows(bounds.size, screens.len(), &self.theme)
                    .bar_at(position - bounds.origin, bounds.size)?;
                Some((Dial::Brightness(screens.get(index)?.monitor), width))
            }
            _ => None,
        }
    }

    /// 大きさが `area` の今のページの、`position` にある、なぞれる再生位置のバー。その幅も返す。
    pub(super) fn track_at(
        &self,
        position: Point<Pixels>,
        area: Size<Pixels>,
    ) -> Option<(TileId, Pixels)> {
        let page = self.pages.get(self.page());
        let index = tile::at(position, page, area, self.theme.tile_gap)?;
        let tile = &page.tiles[index];
        let Widget::Media { artwork } = tile.widget else {
            return None;
        };
        if !self.player.playhead.can_seek() {
            return None;
        }
        let bounds = tile::bounds(tile.place, page.grid, area, self.theme.tile_gap);
        let track = Layout::fit(bounds.size, artwork, &self.theme).track()?;
        let is_inside = track.reach?.contains(&(position - bounds.origin));
        is_inside.then(|| (TileId::new(self.page(), index), track.bar.size.width))
    }

    /// 再生中の曲のタイルが見えているか。
    pub fn shows_media(&self) -> bool {
        shown(self.slide.position(), self.pages.last()).any(|index| {
            let mut tiles = self.pages.get(self.pages.id(index)).tiles.iter();
            tiles.any(|tile| matches!(tile.widget, Widget::Media { .. }))
        })
    }

    /// 進行中の指を中断する。払っていたページは、元の位置へ戻す。
    pub fn cancel_touch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.press = Press::default();
        let now = Instant::now();
        self.slide.put_back(Animation::Slide, now);
        for motion in self.scrolls.values_mut() {
            // 払ったのではないので、その場に近い行で止める。
            motion.throw(px(0.), now);
        }
        cx.notify();
        window.defer(cx, |window, cx| {
            let cancel = TouchEvent {
                phase: TouchPhase::Cancelled,
                ..Default::default()
            };
            window.dispatch_event(PlatformInput::Touch(cancel), cx);
        });
    }

    /// 表示するページを、一度に変える。触れている指は、新しいページのタイルを押さない。
    fn turn_to(&mut self, page: PageId) {
        self.slide = Motion::at(page.index());
        self.press = Press::default();
        self.tapped = None;
    }

    /// ボタンのタイルを押したときのアクションを動かす。
    fn run(&mut self, id: TileId, window: &mut Window, cx: &mut Context<Self>) {
        let pages = self.pages.clone();
        let Widget::Button(Button {
            action: Some(action),
            ..
        }) = &pages.get(id.page).tiles[id.index].widget
        else {
            return;
        };
        match action {
            Action::Launch { path, args } => {
                let events = self.events.clone();
                let launched = action::launch(path.clone(), args.clone(), events, cx);
                Self::report(id, launched, cx);
            }
            Action::Keys(chords) => {
                if let Err(message) = action::press(chords) {
                    self.fail(id, message, cx);
                }
            }
            Action::Page(page) => {
                self.turn_to(*page);
                self.cancel_touch(window, cx);
            }
            Action::NextPage => {
                self.turn_to(self.next_page());
                self.cancel_touch(window, cx);
            }
            Action::Dashboard => {
                // 受け手がなくなるのは、終了するときだけ。
                let _ = self.events.try_send(AppEvent::ToggleDashboard);
            }
            Action::Settings => {
                let _ = self.events.try_send(AppEvent::OpenSettings(None));
            }
        }
    }

    /// 再生中のアプリを操作する。
    fn control(&mut self, id: TileId, command: MediaCommand, cx: &Context<Self>) {
        if let Some(remote) = self.player.remote() {
            Self::report(id, action::control(remote.clone(), command, cx), cx);
        }
    }

    /// `result` が失敗に終わったら、`id` のタイルに出す。
    pub(super) fn report(id: TileId, result: Task<Result<(), &'static str>>, cx: &Context<Self>) {
        cx.spawn(async move |deck, cx| {
            if let Err(message) = result.await {
                // 失敗するのは、設定を読み込み直して、画面が作り直されたときだけ。
                let _ = deck.update(cx, |deck, cx| deck.fail(id, message, cx));
            }
        })
        .detach();
    }

    /// `id` のタイルに、しばらく `message` を出す。
    fn fail(&mut self, id: TileId, message: &'static str, cx: &mut Context<Self>) {
        let failure = Failure {
            message,
            _expiry: Self::after(FAILURE_TIME, cx, move |deck| {
                deck.failures.remove(&id);
            }),
        };
        self.failures.insert(id, failure);
        cx.notify();
    }

    /// `time` が過ぎたら、`change` を行って描き直す。戻り値を破棄すると、何もしない。
    fn after(
        time: Duration,
        cx: &Context<Self>,
        change: impl FnOnce(&mut Self) + 'static,
    ) -> Task<()> {
        cx.spawn(async move |deck, cx| {
            cx.background_executor().timer(time).await;
            // 失敗するのは、設定を読み込み直して、画面が作り直されたときだけ。
            let _ = deck.update(cx, |deck, cx| {
                change(deck);
                cx.notify();
            });
        })
    }

    /// `page` の `target` を、押した色にするか。
    fn is_lit(&self, page: PageId, target: Target) -> bool {
        let tapped = self.tapped.as_ref().map(|tapped| tapped.target);
        page == self.page() && [self.press.target(), tapped].contains(&Some(target))
    }

    /// `id` のタイルに出す、失敗の文。
    pub(super) fn failure(&self, id: TileId) -> Option<&'static str> {
        Some(self.failures.get(&id)?.message)
    }

    /// ウィンドウの中の `area` に置いた、今のページ。`behind` は、止まっているときに後ろに見えるもの。`edge` は、
    /// ドックの付いた辺。
    ///
    /// ページが動いている間は、見えている2ページを並べる。
    pub fn page_at(
        &mut self,
        area: Bounds<Pixels>,
        behind: Option<Behind>,
        edge: Edge,
        scale: f32,
        values: &Values,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.icons.fit(area.size, self.theme.tile_gap, scale);
        self.pictures.fit(area.size, self.theme.tile_gap, scale);
        self.panes.follow(behind);
        let length = Axis::Pages.length(edge, area.size);
        let pages: Vec<_> = visible_pages(self.slide.position(), self.pages.last(), length, scale)
            .map(|(index, shift)| {
                let origin = match edge {
                    Edge::Bottom | Edge::Top => point(shift, px(0.)),
                    Edge::Left | Edge::Right => point(px(0.), shift),
                };
                let place = Bounds::new(origin, area.size);
                self.page_in(self.pages.id(index), place, scale, values, cx)
            })
            .collect();
        // 2つの画面で同じ番号のタイルを、GPUI が取り違えないようにする。
        placed(area)
            .id(("deck", cx.entity_id()))
            .children(pages)
            .children(self.dots(edge, cx))
    }

    /// 画面の左上から数えた `place` に置いた、`page`。
    fn page_in(
        &mut self,
        page: PageId,
        place: Bounds<Pixels>,
        scale: f32,
        values: &Values,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pages = self.pages.clone();
        let tiles = pages.get(page);
        let theme = self.theme;
        let bounds = |tile: &Tile| tile::bounds(tile.place, tiles.grid, place.size, theme.tile_gap);
        let frame =
            |tile: &Tile| tile::frame(tile.place, tiles.grid, place.size, theme.tile_gap, scale);
        // 影とすりガラスは、隣のタイルに掛からないように、先に敷く。
        let under: Vec<_> = tiles
            .tiles
            .iter()
            .filter_map(|tile| {
                let (bounds, theme) = (frame(tile), theme.with(&tile.colors));
                match theme.is_clear {
                    true => Some(material::pane(bounds, self.panes.at(bounds), &theme)),
                    false => material::shadow(bounds, &theme),
                }
            })
            .collect();
        placed(place)
            .id(("page", page.index()))
            .children(under)
            .children(tiles.tiles.iter().enumerate().map(|(index, tile)| {
                let frame = frame(tile);
                self.tile(
                    TileId { page, index },
                    tile,
                    (bounds(tile), frame.size),
                    scale,
                    values,
                    cx,
                )
                .left(frame.left())
                .top(frame.top())
                .w(frame.size.width)
                .h(frame.size.height)
            }))
    }

    /// 今のページの位置を示す点。縁の余白に収めるので、タイルとは重ならない。マウスで押すと、そのページへ変わる。
    ///
    /// 指には小さいので、指では押せない。
    fn dots(&self, edge: Edge, cx: &Context<Self>) -> Option<Div> {
        let is_vertical = edge.is_vertical();
        let dots = (0..=self.pages.last()).map(|index| {
            let color = match index == self.slide.nearest() {
                true => self.theme.dot,
                false => self.theme.other_dot,
            };
            let group = SharedString::from(format!("dot-{index}"));
            let dot = div().size(DOT_SIZE).rounded_full().bg(color);
            let dot = dot.group_hover(group.clone(), |dot| dot.bg(self.theme.dot));
            // 点の間と、縁までを、押せる所にする。
            let reach = (DOT_SIZE + DOT_GAP, MARGIN);
            let (width, height) = if is_vertical {
                (reach.1, reach.0)
            } else {
                reach
            };
            div()
                .id(("dot", index))
                .group(group)
                .w(width)
                .h(height)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(dot)
                // 縁を引いたことにも、払い始めたことにもしない。
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |deck, _, _, cx| {
                    if !deck.is_finger {
                        deck.slide_to(index, cx);
                    }
                }))
        });
        let row = div()
            .relative()
            .flex()
            // 後ろが何色でも、点が見えるようにする。
            .when(self.theme.material == Material::Glass, |row| {
                let ground = div()
                    .absolute()
                    .rounded_full()
                    .bg(self.theme.usual_ground());
                let (along, across) = (px(1.), (MARGIN - DOT_SIZE) / 2. - px(3.));
                row.child(match is_vertical {
                    true => ground.top(along).bottom(along).left(across).right(across),
                    false => ground.left(along).right(along).top(across).bottom(across),
                })
            })
            .children(dots);
        let dots = div()
            .absolute()
            .right_0()
            .bottom_0()
            .flex()
            .items_center()
            .justify_center();
        self.has_other_pages().then(|| match edge {
            Edge::Bottom | Edge::Top => dots.left_0().h(MARGIN).child(row),
            Edge::Left | Edge::Right => dots.top_0().w(MARGIN).child(row.flex_col()),
        })
    }

    fn tile(
        &mut self,
        id: TileId,
        tile: &Tile,
        // `drawn` は、画素にそろえた、描くときの大きさ。
        (bounds, drawn): (Bounds<Pixels>, Size<Pixels>),
        scale: f32,
        values: &Values,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // このタイルの見た目。中身を描く関数には、必ずこれを渡す。
        let theme = self.theme.with(&tile.colors);
        let contents = match &tile.widget {
            Widget::Button(button) => self.button(id, button, bounds, scale, &theme, cx),
            &Widget::Media { artwork } => self.media(id, artwork, bounds, scale, &theme, cx),
            Widget::Volume => self.volume(id, bounds, scale, &values.sound, &theme, cx),
            Widget::Microphone => self.microphone(id, bounds, values.sound.microphone, &theme, cx),
            Widget::Brightness => self.brightness(id, bounds, values.screens.as_deref(), &theme),
            Widget::Timer(minutes) => self.timer(id, minutes, bounds, &values.timer, &theme, cx),
            &Widget::Agents { replies } => self.agents(id, replies, bounds, values, &theme, cx),
            Widget::Picture(picture) => {
                let size = [drawn.width, drawn.height].map(|side| snap(side, scale).0);
                self.picture(id, picture, bounds, size, &theme, cx)
            }
            Widget::View(view) => {
                let contents = widgets::draw(view, values, bounds.size, &theme);
                let marks: Vec<_> = widgets::marks(view, values, bounds.size, &theme)
                    .into_iter()
                    .flat_map(|(product, place)| {
                        self.mark(product.name(), place, values, &theme, cx)
                    })
                    .collect();
                self.frame(id, bounds, &theme)
                    .children(contents)
                    .children(marks)
            }
        };
        let Some(source) = widgets::needs_setup(&tile.widget, values) else {
            return contents;
        };
        self.pressable(contents, id, None, &theme)
            .on_click(cx.listener(move |deck, _, _, _| {
                // 受け手がなくなるのは、終了するときだけ。
                let _ = deck.events.try_send(AppEvent::OpenSettings(Some(source)));
            }))
    }

    fn button(
        &mut self,
        id: TileId,
        button: &Button,
        bounds: Bounds<Pixels>,
        scale: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let contents = Contents::fit(bounds.size).styled(theme.icons);
        let picture = self.icons.styled(button, contents.icon, scale, theme, cx);
        let tile = self.filled(id, bounds, contents, picture, &button.label, theme);
        // 押しても何も起きないボタンは、押した色も付けない。
        if button.action.is_none() {
            return tile;
        }
        self.pressable(tile, id, None, theme)
            .on_click(cx.listener(move |deck, _, window, cx| deck.run(id, window, cx)))
    }

    /// 画像を、タイルの縁まで敷く。`size` は、タイルの幅と高さの物理ピクセル。
    fn picture(
        &mut self,
        id: TileId,
        picture: &Picture,
        bounds: Bounds<Pixels>,
        size: [u32; 2],
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let tile = self.frame(id, bounds, theme);
        let inner = part::inner(bounds.size, theme);
        let words = |parts: Vec<Part>| parts.into_iter().map(Part::draw);
        if picture.path.is_none() {
            return tile.children(words(part::setup(
                Kind::Picture,
                &text::picture::unset(),
                inner,
                theme,
            )));
        }
        let show = self.pictures.get(picture, size, cx);
        let Some(image) = show.image.clone() else {
            // 読み終えるまでは、空けておく。
            let trouble = show.trouble.map(|trouble| trouble.lines());
            let lines = trouble.map(|lines| part::note(&lines, inner, theme));
            return tile.children(words(lines.unwrap_or_default()));
        };
        let image = pictures::draw(image, picture, bounds.size, theme.radius);
        let tile = tile.child(image);
        if !self.pictures.can_turn(picture) {
            return tile;
        }
        // 押した色は、画像の上に薄く重ねる。
        let mut shade = *theme;
        shade.pressed.a = 0.35;
        let cover = div().absolute().size_full().rounded(theme.radius);
        let picture = picture.clone();
        let cover = self
            .pressable(cover.id("next"), id, None, &shade)
            .on_click(cx.listener(move |deck, _, _, cx| {
                deck.pictures.turn(&picture, size, cx);
            }));
        tile.child(cover)
    }

    /// 再生中の曲と、その操作のタイル。`shows_artwork` でなければ、絵を出さない。
    fn media(
        &mut self,
        id: TileId,
        shows_artwork: bool,
        bounds: Bounds<Pixels>,
        scale: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let now = self.player.now().cloned();
        let layout = Layout::fit(bounds.size, shows_artwork && now.is_some(), theme);
        let position = self.player.playhead.at(SystemTime::now());
        let track = position.zip(layout.track());
        let Layout::Parts {
            artwork,
            mut words,
            stacked,
            buttons,
        } = layout
        else {
            let contents = Contents::fit(bounds.size);
            let symbol = glyph(self.player.symbol(MediaCommand::Toggle), contents.icon);
            let tile = self.filled(id, bounds, contents, Some(symbol), "", theme);
            return self.controls(tile, id, MediaCommand::Toggle, theme, cx);
        };
        let failure = self.failure(id);
        let picture = artwork.zip(now).map(|(bounds, now)| {
            let picture = self.artwork(&now, bounds.size.height, scale, theme, cx);
            placed(bounds).child(picture)
        });
        let buttons: Vec<_> = buttons
            .into_iter()
            .map(|(command, bounds)| {
                let side = bounds.size.width.min(bounds.size.height) * 0.32;
                let button = placed(bounds)
                    .id(command as usize)
                    .rounded(theme.inner_radius)
                    .child(glyph(self.player.symbol(command), side.round()));
                let button = material::button(button, theme);
                self.controls(button, id, command, theme, cx)
            })
            .collect();
        let track = track.map(|(position, track)| {
            words = track.words;
            self.track(position, &track, theme)
        });
        let text = self.player.words(failure, words.size, stacked, theme);
        self.frame(id, bounds, theme)
            .children(picture)
            .child(placed(words).child(text))
            .children(track.into_iter().flatten())
            .children(buttons)
    }

    /// 再生位置のバーと、時刻。
    fn track(
        &self,
        (position, length): (Duration, Duration),
        track: &Track,
        theme: &Theme,
    ) -> Vec<Div> {
        let mut bar = track.bar;
        if self.player.playhead.is_held() {
            // 指で動かしていることを、太さで示す。
            bar = bar.extend(Edges {
                top: bar.size.height / 2.,
                bottom: bar.size.height / 2.,
                ..Edges::default()
            });
        }
        let mut done = bar;
        done.size.width *= position.div_duration_f32(length).clamp(0., 1.);
        let mut parts = vec![Part::fill(bar, theme.track), Part::fill(done, theme.accent)];
        if let Some(row) = track.times {
            let time = |align, time| Part::text(row, align, clock(time), px(15.), theme.muted);
            parts.push(time(Align::Left, position));
            parts.push(time(Align::Right, length));
        }
        parts.into_iter().map(Part::draw).collect()
    }

    /// `id` のタイルの枠。
    pub(super) fn frame(&self, id: TileId, bounds: Bounds<Pixels>, theme: &Theme) -> Stateful<Div> {
        let tile = placed(bounds)
            .id(("tile", id.index))
            .overflow_hidden()
            .rounded(theme.radius)
            .text_color(theme.text);
        match self.failure(id) {
            Some(_) => tile.bg(theme.failure),
            None => material::tile(tile, theme),
        }
    }

    /// 絵とラベルを縦に並べたタイル。失敗していたら、絵の代わりに文を出す。
    fn filled(
        &self,
        id: TileId,
        bounds: Bounds<Pixels>,
        contents: Contents,
        picture: Option<AnyElement>,
        label: &str,
        theme: &Theme,
    ) -> Stateful<Div> {
        let picture = match self.failure(id) {
            Some(message) => Some(
                div()
                    .w_full()
                    .h(contents.icon)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_center()
                    .line_height(relative(1.2))
                    .child(message)
                    .into_any_element(),
            ),
            None => picture,
        };
        tile::fill(self.frame(id, bounds, theme), &contents, picture, label)
    }

    /// 押している間と、離した直後に、`element` の色を変える。
    ///
    /// `element` は、`id` のタイル全体か、その中の `piece`。
    pub(super) fn pressable(
        &self,
        element: Stateful<Div>,
        id: TileId,
        piece: Option<Piece>,
        theme: &Theme,
    ) -> Stateful<Div> {
        self.pressable_as(element, id, piece, theme.pressed.into())
    }

    /// 押している間の地を、`pressed` にする。
    pub(super) fn pressable_as(
        &self,
        element: Stateful<Div>,
        id: TileId,
        piece: Option<Piece>,
        pressed: Background,
    ) -> Stateful<Div> {
        let target = Target {
            tile: id.index,
            piece,
        };
        element
            .when(self.is_lit(id.page, target), |element| element.bg(pressed))
            .when(!self.is_dragged, |element| {
                element.active(|style| style.bg(pressed))
            })
    }

    /// `element` を、再生中のアプリを操作するボタンにする。使えない操作なら、薄くする。
    fn controls(
        &self,
        element: Stateful<Div>,
        id: TileId,
        command: MediaCommand,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        if !self.player.can(command) {
            return element.opacity(theme.disabled);
        }
        self.pressable(element, id, Some(Piece::Media(command)), theme)
            .on_click(cx.listener(move |deck, _, _, cx| deck.control(id, command, cx)))
    }

    /// 一辺が `side` の場所に置く、曲の絵。なければ、アプリのアイコンを台に載せる。
    fn artwork(
        &mut self,
        now: &NowPlaying,
        side: Pixels,
        scale: f32,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let icon = now.icon.as_deref();
        let (icon_pixels, icon_side) = snap(side * ICON_SHARE, scale);
        let (pixels, side) = snap(side, scale);
        if let Some(artwork) = self.player.artwork() {
            let (image, area) = self.icons.artwork(artwork, pixels);
            if now.artwork.is_none()
                && let Some(icon) = icon
            {
                // 前の曲の絵が残っている間に、アイコンを読んでおく。
                self.icons.get(icon, icon_pixels, cx);
            }
            // 正方形の場所の中央に置く。場所を絵に合わせると、曲が変わるたびにボタンが動く。
            let [width, height] = area.map(|side| px(side as f32 / scale));
            let [left, top] = area.map(|side| px(((pixels - side) / 2) as f32 / scale));
            let picture = img(image)
                .absolute()
                .left(left)
                .top(top)
                .w(width)
                .h(height)
                .object_fit(ObjectFit::Cover)
                .rounded(theme.inner_radius);
            return div()
                .relative()
                .size(side)
                .child(picture)
                .into_any_element();
        }
        let (picture, color) = match icon.map(|icon| self.icons.get(icon, icon_pixels, cx)) {
            Some(IconImage::Loading { .. }) => return div().size(side).into_any_element(),
            Some(IconImage::Ready { image, color, .. }) => {
                let icon = img(image.clone())
                    .size(icon_side)
                    .object_fit(ObjectFit::Contain);
                (icon.into_any_element(), *color)
            }
            Some(IconImage::Unavailable) | None => (glyph(MUSIC, side * 0.5), None),
        };
        let [bright, dark] = theme.plate(color);
        material::raised(div(), theme)
            .size(side)
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.inner_radius)
            .bg(linear_gradient(
                145.,
                linear_color_stop(bright, 0.),
                linear_color_stop(dark, 1.),
            ))
            .child(picture)
            .into_any_element()
    }
}

/// `position` にいるときに見えているページ。止まっていれば1つ、動いている間は2つ。
fn shown(position: f32, last: usize) -> RangeInclusive<usize> {
    // 動きの計算の端数で、端をわずかに越えても、ないページは出さない。
    position.floor().max(0.) as usize..=(position.ceil() as usize).min(last)
}

/// 見えているページの番号と、今の位置からのずれ。ページは、`length` ずつ離れて並ぶ。
///
/// ずれは、`Panel` と同じ理由で、物理ピクセルに丸める。
fn visible_pages(
    position: f32,
    last: usize,
    length: Pixels,
    scale: f32,
) -> impl Iterator<Item = (usize, Pixels)> {
    shown(position, last).map(move |index| {
        let shift = length * (index as f32 - position) * scale;
        (index, px(shift.as_f32().round() / scale))
    })
}

#[cfg(test)]
mod tests {
    use crate::plugin::agents::Feed;
    use std::path::Path;

    use gpui::{Point, point};

    use super::{super::tile::tests::DOCK, *};
    use crate::{
        config::{self, Metric},
        platform::{
            brightness::Screen,
            volume::{App, Sound, Volume},
        },
        surface::MonitorId,
        widgets::timer::Command,
    };

    /// 1列目のタイルは、`main` では2番目、`second` では1番目。
    const PAGES: &str = r#"
        version = 1
        [[pages]]
        id = "main"
        [[pages.tiles]]
        widget = "button"
        pos = [2, 1]
        label = "次へ"
        action = { type = "page", to = "second" }
        [[pages.tiles]]
        widget = "button"
        pos = [1, 1]
        label = "次へ"
        action = { type = "page", to = "second" }
        [[pages]]
        id = "second"
        [[pages.tiles]]
        widget = "button"
        pos = [1, 1]
        label = "戻る"
        action = { type = "page", to = "main" }
        [[pages.tiles]]
        widget = "button"
        pos = [3, 1]
        label = "ない"
        action = { type = "launch", path = 'C:\Skimado-no-such-dir\app.exe' }
    "#;

    const COLUMN_1: Point<Pixels> = point(px(89.), px(65.));

    fn deck() -> Deck {
        deck_of(PAGES)
    }

    /// `config` のドックの画面。
    fn deck_of(config: &str) -> Deck {
        let config = config::parse(config, Path::new("")).unwrap();
        let (events, _) = async_channel::unbounded();
        new_deck(config.pages, PageId::default(), events)
    }

    fn new_deck(pages: Arc<Pages>, page: PageId, events: Sender<AppEvent>) -> Deck {
        let (player, theme) = (Player::default(), Theme::default());
        Deck::new(pages, page, player, theme, events, Default::default())
    }

    /// 2つ目のページ。
    fn second(deck: &Deck) -> PageId {
        match &deck.pages.get(PageId::default()).tiles[0].widget {
            Widget::Button(Button {
                action: Some(Action::Page(page)),
                ..
            }) => *page,
            _ => panic!("ページを変えるボタンではない"),
        }
    }

    /// 今のページの `tile` 番目の、全体が1つのボタンになるタイル。
    fn button(tile: usize) -> Target {
        Target { tile, piece: None }
    }

    impl Deck {
        /// 指の通知を送り、GPUI に渡す段階を返す。
        fn send(&mut self, phase: TouchPhase) -> Option<TouchPhase> {
            let area = Bounds::new(point(px(0.), px(960.)), DOCK);
            let touch = TouchEvent {
                phase,
                position: area.origin + COLUMN_1,
                ..Default::default()
            };
            self.feel(touch, true, area, &Values::default())
                .map(|touch| touch.phase)
        }

        /// 今のページで、失敗の文が出ているタイルの番号。
        fn failed(&self) -> Vec<usize> {
            (0..2)
                .filter(|&index| {
                    let page = self.page();
                    self.failure(TileId { page, index }).is_some()
                })
                .collect()
        }
    }

    #[test]
    fn finger_presses_the_tile_of_the_page_on_screen() {
        let mut deck = deck();
        deck.send(TouchPhase::Started);
        assert_eq!(deck.press.target(), Some(button(1)));
        deck.send(TouchPhase::Ended);

        deck.turn_to(second(&deck));
        deck.send(TouchPhase::Started);
        assert_eq!(deck.press.target(), Some(button(0)));
    }

    #[test]
    fn button_without_an_action_is_not_pressed() {
        let tile = "widget = \"button\"\npos = [1, 1]\nspan = [12, 2]\nlabel = \"\"\n";
        let page = format!("version = 1\n[[pages]]\nid = \"a\"\n[[pages.tiles]]\n{tile}");
        for (action, pressed) in [
            ("", None),
            (
                "action = { type = \"page\", to = \"a\" }\n",
                Some(button(0)),
            ),
        ] {
            let mut deck = deck_of(&format!("{page}{action}"));
            deck.send(TouchPhase::Started);
            assert_eq!(deck.press.target(), pressed);
        }
    }

    #[test]
    fn tapped_tile_stays_lit_only_on_its_own_page() {
        let mut deck = deck();
        deck.tapped = Some(Tapped {
            target: button(1),
            _expiry: Task::ready(()),
        });
        let (main, second) = (PageId::default(), second(&deck));
        let lit = |deck: &Deck, page| [0, 1].map(|tile| deck.is_lit(page, button(tile)));
        assert_eq!(lit(&deck, main), [false, true]);
        assert_eq!(lit(&deck, second), [false, false], "並んで見えるページ");
        deck.turn_to(second);
        assert_eq!(lit(&deck, second), [false, false]);
    }

    #[test]
    fn only_the_tapped_button_of_the_tile_stays_lit() {
        let next = Target {
            tile: 1,
            piece: Some(Piece::Media(MediaCommand::Next)),
        };
        let mut deck = deck();
        deck.tapped = Some(Tapped {
            target: next,
            _expiry: Task::ready(()),
        });
        assert!(deck.is_lit(deck.page(), next));
        for piece in [
            None,
            Some(Piece::Media(MediaCommand::Toggle)),
            Some(Piece::Mute(2)),
        ] {
            assert!(!deck.is_lit(deck.page(), Target { piece, ..next }));
        }
    }

    /// 何も再生していないときの `media`、出力先のない `volume`、マイクのない `microphone`、見るだけのウィジェット。
    #[test]
    fn tiles_with_nothing_to_press_ignore_the_finger() {
        for widget in [
            "media",
            "volume",
            "microphone",
            "brightness",
            "clock",
            "calendar",
            "system",
        ] {
            let deck = deck_of(&format!(
                "version = 1\n[[pages]]\nid = \"main\"\n[[pages.tiles]]\n\
                 widget = \"{widget}\"\npos = [1, 1]\nspan = [5, 2]"
            ));
            for x in (0..800).step_by(10) {
                for y in (0..240).step_by(10) {
                    let position = point(px(x as f32), px(y as f32));
                    let found = deck.target(position, DOCK, &Values::default());
                    assert_eq!(found, None, "{widget} {position:?}");
                    let slider = deck.slider_at(position, DOCK, &Values::default());
                    assert_eq!(slider, None, "{widget} {position:?}");
                }
            }
        }
    }

    /// 5列2行のタイルでは、帯が3本になる。
    #[test]
    fn volume_is_muted_by_the_icon_and_slid_anywhere_on_the_bar() {
        let deck = deck_of(
            "version = 1\n[[pages]]\nid = \"main\"\n[[pages.tiles]]\n\
             widget = \"volume\"\npos = [2, 1]\nspan = [4, 2]",
        );
        let volume = Volume {
            level: 0.5,
            is_muted: false,
        };
        let app = |id: usize| App {
            id: id.to_string().into(),
            name: "".into(),
            icon: "".into(),
            volume,
            is_active: true,
        };
        let sound = Sound {
            master: Some(volume),
            microphone: None,
            apps: (0..8).map(app).collect(),
        };
        let mut values = Values::of(&[]);
        values.sound = sound;
        let at = |x, y| {
            let position = point(px(x), px(y));
            let piece = deck
                .target(position, DOCK, &values)
                .and_then(|target| target.piece);
            let slider = deck.slider_at(position, DOCK, &values);
            let slider = slider.map(|(dial, _)| dial);
            (piece, slider)
        };
        let dial = |line| Some(Dial::Volume(line));
        assert_eq!(at(200., 60.), (Some(Piece::Mute(0)), dial(Line::Master)));
        assert_eq!(at(500., 60.), (None, dial(Line::Master)));
        assert_eq!(
            at(200., 190.),
            (Some(Piece::Mute(2)), dial(Line::App("1".into())))
        );
        assert_eq!(at(100., 60.), (None, None), "左の空いた所");
        let mut needs = Needs::default();
        deck.add_needs(&mut needs);
        assert!(needs.sound);
    }

    #[test]
    fn microphone_is_muted_and_slid_anywhere_on_the_tile() {
        let deck = deck_of(
            "version = 1\n[[pages]]\nid = \"main\"\n[[pages.tiles]]\n\
             widget = \"microphone\"\npos = [2, 1]\nspan = [1, 2]",
        );
        let mut values = Values::of(&[]);
        values.sound.microphone = Some(Volume {
            level: 0.5,
            is_muted: false,
        });
        for (x, y) in [(180., 20.), (240., 120.), (315., 220.)] {
            let position = point(px(x), px(y));
            let target = deck.target(position, DOCK, &values).unwrap();
            assert_eq!(target.piece, Some(Piece::Mute(0)));
            let (line, width) = deck.slider_at(position, DOCK, &values).unwrap();
            assert_eq!(line, Dial::Volume(Line::Microphone));
            assert!(width > px(140.) && width < px(150.), "{width}");
        }
        let mut needs = Needs::default();
        deck.add_needs(&mut needs);
        assert!(needs.sound);
        // オフの間は、押せるが、なぞれない。
        values.sound.microphone = Some(Volume {
            level: 0.5,
            is_muted: true,
        });
        let position = point(px(240.), px(120.));
        assert!(deck.target(position, DOCK, &values).is_some());
        assert_eq!(deck.slider_at(position, DOCK, &values), None);
    }

    #[test]
    fn brightness_is_slid_but_never_pressed() {
        let deck = deck_of(
            "version = 1\n[[pages]]\nid = \"main\"\n[[pages.tiles]]\n\
             widget = \"brightness\"\npos = [1, 1]\nspan = [4, 2]",
        );
        let screen = |id| Screen {
            monitor: MonitorId(id),
            name: "モニター".into(),
            level: 0.5,
            is_fixed: false,
            is_hdr: false,
        };
        let mut values = Values::of(&[]);
        values.screens = Some(vec![screen(7), screen(8)]);
        for (y, id) in [(50., 7), (150., 8)] {
            let position = point(px(60.), px(y));
            assert_eq!(deck.target(position, DOCK, &values), None);
            let (dial, _) = deck.slider_at(position, DOCK, &values).unwrap();
            assert_eq!(dial, Dial::Brightness(MonitorId(id)));
        }
        values.screens = Some(Vec::new());
        assert_eq!(deck.slider_at(point(px(60.), px(50.)), DOCK, &values), None);
        let mut needs = Needs::default();
        deck.add_needs(&mut needs);
        assert!(needs.brightness && !needs.sound);
    }

    /// 2列2行のタイルには、分数のボタンが2×2に並ぶ。動いている間は、下に2つ。
    #[test]
    fn timer_buttons_follow_the_state_of_the_timer() {
        let deck = deck_of(
            "version = 1\n[[pages]]\nid = \"main\"\n[[pages.tiles]]\n\
             widget = \"timer\"\npos = [1, 1]\nspan = [2, 2]",
        );
        let mut values = Values::of(&[]);
        let at = |values: &Values, x, y| {
            let target = deck.target(point(px(x), px(y)), DOCK, values)?;
            match target.piece? {
                Piece::Timer(command) => Some(command),
                piece => panic!("{piece:?}"),
            }
        };
        assert_eq!(at(&values, 90., 60.), Some(Command::Start(3)));
        assert_eq!(at(&values, 250., 170.), Some(Command::Start(25)));
        values.timer.apply(Command::Start(3), Instant::now());
        assert_eq!(at(&values, 90., 60.), None, "残りの時間");
        assert_eq!(at(&values, 90., 180.), Some(Command::Pause));
        assert_eq!(at(&values, 250., 180.), Some(Command::Stop));
        let mut needs = Needs::default();
        deck.add_needs(&mut needs);
        assert!(needs.timer);
    }

    #[test]
    fn only_the_values_of_the_pages_on_screen_are_needed() {
        let page = |id: &str, tile: &str| {
            format!("[[pages]]\nid = \"{id}\"\n[[pages.tiles]]\npos = [1, 1]\n{tile}\n")
        };
        let mut deck = deck_of(&format!(
            "version = 1\n{}{}{}",
            page("time", "widget = \"clock\""),
            page("load", "widget = \"system\"\nshow = [\"cpu\", \"disk:D\"]"),
            page("song", "widget = \"media\""),
        ));
        let needs = |time, metrics: &[Metric]| {
            let mut needs = Needs::default();
            needs.add(metrics);
            needs.time = time;
            needs
        };
        let load = [Metric::Cpu, Metric::Disk('D')];
        for (page, travel, expected) in [
            (0, 0., needs(true, &[])),
            (0, 10., needs(true, &load)),
            (1, 0., needs(false, &load)),
            (1, -10., needs(true, &load)),
            (2, 0., needs(false, &[])),
            (2, -10., needs(false, &load)),
            // 端より先へ払っている間。
            (0, -10., needs(true, &[])),
        ] {
            deck.slide = Motion::at(page);
            deck.slide.grab(page, 2, px(1920.));
            deck.slide.drag(px(travel));
            let mut found = Needs::default();
            deck.add_needs(&mut found);
            assert_eq!(found, expected, "{page} から {travel} px");
        }
    }

    #[test]
    fn seconds_are_needed_only_by_the_clock_that_shows_them() {
        let clock = |line: &str| {
            let deck = deck_of(&format!(
                "version = 1\n[[pages]]\nid = \"main\"\n[[pages.tiles]]\n\
                 widget = \"clock\"\npos = [1, 1]\n{line}\n\
                 [[pages.tiles]]\nwidget = \"clock\"\npos = [2, 1]"
            ));
            let mut needs = Needs::default();
            deck.add_needs(&mut needs);
            (needs.time, needs.seconds)
        };
        assert_eq!(clock(""), (true, false));
        assert_eq!(clock("seconds = false"), (true, false));
        assert_eq!(clock("seconds = true"), (true, true));
    }

    #[test]
    fn finger_is_dropped_when_another_page_appears_under_it() {
        let mut deck = deck();
        deck.send(TouchPhase::Started);
        deck.turn_to(second(&deck));
        assert_eq!(deck.press.target(), None);
        assert_eq!(deck.send(TouchPhase::Ended), None);
        assert_eq!(deck.send(TouchPhase::Started), Some(TouchPhase::Started));
        assert_eq!(deck.send(TouchPhase::Ended), Some(TouchPhase::Ended));
    }

    #[test]
    fn failure_is_shown_only_on_the_tile_that_failed() {
        let mut deck = deck();
        let (main, second) = (PageId::default(), second(&deck));
        let failure = Failure {
            message: "起動できません",
            _expiry: Task::ready(()),
        };
        deck.failures.insert(
            TileId {
                page: second,
                index: 1,
            },
            failure,
        );
        assert_eq!(deck.failed(), [0; 0], "起動が終わる前に移った、別のページ");
        deck.turn_to(second);
        assert_eq!(deck.failed(), [1]);
        deck.turn_to(main);
        assert_eq!(deck.failed(), [0; 0]);
    }

    #[test]
    fn two_pages_are_drawn_only_while_they_move() {
        let shown = |position: f32| -> Vec<_> {
            visible_pages(position, 2, px(1920.), 1.)
                .map(|(index, shift)| (index, shift.as_f32()))
                .collect()
        };
        assert_eq!(shown(1.), [(1, 0.)]);
        assert_eq!(shown(1.25), [(1, -480.), (2, 1440.)]);
        assert_eq!(shown(0.5), [(0, -960.), (1, 960.)]);
        // 計算の端数で、端をわずかに越えたとき。
        assert_eq!(shown(-0.0001), [(0, 0.)]);
        assert_eq!(shown(2.0001), [(2, 0.)]);
    }

    /// 倍率 150%。
    #[test]
    fn pages_move_by_whole_physical_pixels() {
        for step in 0..=100 {
            for (_, shift) in visible_pages(step as f32 / 50., 2, px(1280.), 1.5) {
                let shift = shift.as_f32() * 1.5;
                assert!((shift - shift.round()).abs() < 1e-3, "{shift}");
            }
        }
    }

    #[test]
    fn reloaded_deck_stays_on_its_page_only_while_the_page_exists() {
        let deck = deck();
        let reload = |pages: &Arc<Pages>, page| {
            let (events, _) = async_channel::unbounded();
            new_deck(pages.clone(), page, events).page()
        };
        let second = second(&deck);
        assert_eq!(reload(&deck.pages, second), second);
        let single = deck_of("version = 1\n[[pages]]\nid = \"main\"").pages;
        assert_eq!(reload(&single, second), PageId::default());
    }

    #[test]
    fn tile_that_waits_for_the_user_is_pressed_as_a_whole() {
        let deck = deck_of(
            r#"version = 1
[[pages]]
id = "main"
[[pages.tiles]]
widget = "events"
pos = [1, 1]
span = [4, 2]
[[pages.tiles]]
widget = "agents"
pos = [5, 1]
span = [4, 2]
[[pages.tiles]]
widget = "clock"
pos = [9, 1]
span = [4, 2]
"#,
        );
        let at = |x: f32, values: &Values| deck.target(point(px(x), px(120.)), DOCK, values);
        let mut values = Values::default();
        assert_eq!(at(300., &values), Some(button(0)), "カレンダーがない");
        assert_eq!(at(950., &values), Some(button(1)), "追加機能がオフ");
        assert_eq!(at(1600., &values), None, "時計は、押せない");
        values.agents_feed = Feed::Loading;
        assert_eq!(at(950., &values), None, "オンにしたら、押せない");
    }

    #[test]
    fn next_page_goes_around_but_the_wheel_stops_at_the_ends() {
        let mut deck = deck_of(
            "version = 1\n[[pages]]\nid = \"a\"\n[[pages]]\nid = \"b\"\n[[pages]]\nid = \"c\"\n",
        );
        let mut seen = Vec::new();
        for _ in 0..4 {
            seen.push(deck.page().index());
            let next = deck.next_page();
            deck.turn_to(next);
        }
        assert_eq!(seen, [0, 1, 2, 0]);
        let stop = |deck: &Deck, pages| deck.beside(pages);
        deck.turn_to(deck.pages.id(2));
        assert_eq!((stop(&deck, 1), stop(&deck, -1)), (2, 1));
        deck.turn_to(PageId::default());
        assert_eq!((stop(&deck, -1), stop(&deck, 1)), (0, 1));
    }
}
