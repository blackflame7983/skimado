//! GPUI の描画。`HWND` や Win32 の型を持ち込まない。

mod agents;
mod areas;
mod backdrop;
mod brightness;
mod deck;
pub mod icons;
pub mod material;
mod microphone;
mod motion;
mod notice;
pub mod pictures;
pub mod plate;
mod press;
mod resize;
mod swipe;
#[cfg(test)]
mod tests;
pub mod tile;
mod timer;
mod volume;

use std::{
    iter, mem,
    ops::RangeInclusive,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use async_channel::Sender;
use gpui::{
    App, AppContext as _, Bounds, ClickEvent, Context, CursorStyle, DevicePixels, Div, Entity,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, ParentElement as _, Pixels, Point, Render, RenderImage, ScrollDelta,
    ScrollEvent, ScrollSource, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Task, TouchEvent, TouchId, TouchPhase, Window, canvas, div, img, point,
    prelude::FluentBuilder as _, px, relative, size,
};

use self::{
    agents::List,
    areas::{Areas, Panel},
    backdrop::{Backdrop, Behind, Painter, Scene},
    deck::{Control, Deck, TileId},
    motion::{Motion, Progress},
    notice::{News, Zone},
    press::SLOP,
    resize::{Holder, Resize},
    swipe::{Axis, Finger, Turn, Under, Wheel},
    tile::MARGIN,
};
use crate::{
    action,
    app::AppEvent,
    config::{Animation, Config, Edge, Material, Pages, Swipe, trace::Burst},
    platform::{
        brightness::Target,
        media::{NowPlaying, Remote},
        wallpaper::Mirror,
        wheel,
    },
    surface::PhysRect,
    text,
    theme::Theme,
    widgets::{
        live::{Dial, Live, Needs},
        media::Player,
        part::placed,
        playhead::SEEKING,
        source::Source,
        timer::Command,
    },
};

/// 曲が変わってから絵が届くまで、前の曲の絵を残しておく時間。
const OLD_ARTWORK_TIME: Duration = Duration::from_millis(500);

/// `DockView::fail` の文を出しておく時間。
const FAILURE_TIME: Duration = Duration::from_secs(6);

/// AI が設定を変えたことを知らせる札を、出しておく時間。
const NOTICE_TIME: Duration = Duration::from_secs(15);

/// 札が急に出たとき、押しても何も起きない時間。下のタイルを押すつもりの指で、元に戻してしまわないようにする。
const SUDDEN: Duration = Duration::from_millis(500);

/// ダッシュボードの板が止まる位置。
const CLOSED: usize = 0;
const OPEN: usize = 1;

/// 押したマウスがこれより動いたら、クリックではなく、払っているか、音量をなぞっている。
const MOUSE_SLOP: f64 = 8.;

/// マウスを、指と同じように追うときの番号。
const MOUSE: TouchId = TouchId(u64::MAX);

/// ドックと、開いている間のダッシュボードの画面。
pub struct DockView {
    events: Sender<AppEvent>,
    /// ドックが付いた辺と、その厚さ。
    strip: (Edge, DevicePixels),
    /// 設定の厚さと、選べる範囲。論理ピクセル。
    thickness: (u32, RangeInclusive<u32>),
    /// 縁を引いて、厚さを変えている間だけある。
    resize: Option<Resize>,
    /// 縁に触れて、引けるようになるのを待っている指。
    hold: Option<Hold>,
    /// ダッシュボードの板の動き。
    panel: Motion,
    animation: Animation,
    swipe: Swipe,
    /// 触れている指か、押しているマウスと、始めた画面。
    finger: Option<(Finger, Entity<Deck>)>,
    /// 触れ始めた、音量の帯か再生位置のバー。
    slider: Option<Slider>,
    /// 触れ始めた一覧。
    list: Option<List>,
    wheel: Wheel,
    /// マウスで払い始めて、まだ離していない。離した所のボタンを、押したことにしない。途中で中断しても残す。
    has_dragged: bool,
    /// 触れ始めた画面が動いている間に、その指から届いた通知。止まってから渡す。
    waiting: Vec<TouchEvent>,
    /// 札に触れている指と、触れたところ。
    plate_finger: Option<(TouchId, Plate)>,
    /// 最後に読めた設定の画面。起動してから一度も読めていなければ `None`。
    decks: Option<Decks>,
    /// 最後に設定を読み込んだときの誤り。
    error: Option<SharedString>,
    /// しばらくだけ出す、失敗の文。
    failure: Option<(SharedString, Task<()>)>,
    /// しばらくだけ出す、AI が設定を変えたことを知らせる札。
    notice: Option<Notice>,
    /// 更新を知らせる札を出した時刻。押すまで出しておく。AI の札があれば、その後ろで待つ。
    update: Option<Instant>,
    /// 画面を作り直しても残るように、ここで持つ。
    player: Player,
    /// 再生位置を進めて、描き直すまで待つ。進んでいて、見えている間だけある。
    ticking: Option<Task<()>>,
    /// 前の曲の絵を残している間だけある。
    old_artwork: Option<Task<()>>,
    /// 見るだけのウィジェットの値。
    live: Entity<Live>,
    /// ドックが画面に出ているか。隠れているか、全画面のウィンドウの後ろにあれば `false`。
    is_visible: bool,
    theme: Theme,
    wallpaper: Backdrop,
    /// リソースの棒を、なめらかに動かすか。
    is_smooth: bool,
}

/// 左右になぞって値を変えるもの。どれも、最後の値は幅。
enum Slider {
    Dial(Dial, Pixels),
    /// 再生位置。
    Track(TileId, Pixels),
}

/// AI が設定を変えたことを知らせる札。
struct Notice {
    burst: Burst,
    /// 出した時刻。
    since: Instant,
    _expiry: Task<()>,
}

/// タイルに重ねた札の、押せるところ。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Plate {
    /// 「時間です」の札。
    Alarm,
    /// AI の変更か、更新を知らせる札。
    Notice(Zone),
}

/// ドックの縁を押したままにしている指。
struct Hold {
    finger: TouchId,
    start: Point<Pixels>,
    /// 今の位置。
    at: Point<Pixels>,
    _wait: Task<()>,
}

struct Decks {
    dock: Entity<Deck>,
    /// 設定になければ `None`。閉じている間も、見ていたページを残すために持つ。
    dashboard: Option<Entity<Deck>>,
}

impl Decks {
    fn iter(&self) -> impl Iterator<Item = &Entity<Deck>> {
        iter::once(&self.dock).chain(&self.dashboard)
    }

    /// `config` のページをそのまま出しているか。
    fn has_pages_of(&self, config: &Config, cx: &App) -> bool {
        let wanted = config.dashboard.as_ref().map(|dashboard| &dashboard.pages);
        let shown = self.dashboard.as_ref().map(|deck| deck.read(cx).pages());
        self.dock.read(cx).pages() == &config.pages && shown == wanted
    }
}

impl DockView {
    pub fn new(events: Sender<AppEvent>, cx: &mut Context<Self>) -> Self {
        let live = cx.new(|_| Live::default());
        let woken = live.downgrade();
        cx.on_system_wake(move |cx| {
            // 失敗するのは、終了中だけ。
            let _ = woken.update(cx, |live, cx| live.wake(cx));
        })
        .detach();
        Self {
            events,
            // 置く場所が決まるまでは、全体をドックとして扱う。
            strip: (Edge::Bottom, DevicePixels(i32::MAX)),
            thickness: (0, 0..=0),
            resize: None,
            hold: None,
            panel: Motion::default(),
            animation: Animation::default(),
            swipe: Swipe::default(),
            finger: None,
            slider: None,
            list: None,
            wheel: Wheel::default(),
            has_dragged: false,
            waiting: Vec::new(),
            plate_finger: None,
            decks: None,
            error: None,
            failure: None,
            notice: None,
            update: None,
            player: Player::default(),
            ticking: None,
            old_artwork: None,
            live,
            is_visible: false,
            theme: Theme::default(),
            wallpaper: Backdrop::default(),
            is_smooth: false,
        }
    }

    /// 読めた設定に合わせる。ページが前と同じなら、画面を作り直さず、触れている指もそのままにする。
    pub fn show(&mut self, config: &Config, window: &mut Window, cx: &mut Context<Self>) {
        self.theme = Theme::shown(&config.look, cx);
        self.is_smooth = config.look.smooth;
        self.follow_wallpaper(cx);
        self.swipe = config.swipe;
        if let Some(dashboard) = &config.dashboard {
            self.animation = dashboard.animation;
        }
        self.live.update(cx, |live, cx| {
            live.set_calendars(config.calendars.clone(), cx);
            live.set_plugins(&config.plugins, cx);
        });
        let decks = self.decks.as_ref();
        if decks.is_some_and(|decks| decks.has_pages_of(config, cx)) {
            for deck in self.decks.iter().flat_map(Decks::iter) {
                deck.update(cx, |deck, cx| deck.set_theme(self.theme, cx));
            }
        } else {
            self.rebuild(config, window, cx);
        }
        cx.notify();
    }

    /// 画面を作り直す。見ていたページと、読み終わったアイコンは引き継ぐ。
    fn rebuild(&mut self, config: &Config, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_touch(window, cx);
        let last = self.decks.take();
        let mut deck = |pages: &Arc<Pages>, last: Option<Entity<Deck>>| {
            let last = last.map(|last| last.update(cx, |last, _| (last.page(), last.hand_over())));
            let (page, images) = last.unwrap_or_default();
            let (player, events) = (self.player.clone(), self.events.clone());
            let deck =
                cx.new(|_| Deck::new(pages.clone(), page, player, self.theme, events, images));
            cx.subscribe(&deck, |view, _, control, cx| view.control(control, cx))
                .detach();
            deck
        };
        let (dock, dashboard) = last.map(|last| (last.dock, last.dashboard)).unzip();
        self.decks = Some(Decks {
            dock: deck(&config.pages, dock),
            dashboard: config
                .dashboard
                .as_ref()
                .map(|config| deck(&config.pages, dashboard.flatten())),
        });
        if config.dashboard.is_none() {
            self.panel = Motion::default();
        }
    }

    /// 設定を読み込んだときの誤りを、画面に重ねる。なければ消す。
    pub fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.error = error.map(SharedString::from);
        cx.notify();
    }

    /// `message` を、しばらくの間だけ画面に重ねる。
    pub fn fail(&mut self, message: String, cx: &mut Context<Self>) {
        let expiry = cx.spawn(async move |view, cx| {
            cx.background_executor().timer(FAILURE_TIME).await;
            // 失敗するのは、終了中だけ。
            let _ = view.update(cx, |view, cx| {
                view.failure = None;
                cx.notify();
            });
        });
        self.failure = Some((message.into(), expiry));
        cx.notify();
    }

    /// AI が設定を変えたことを、しばらくの間だけ知らせる。もう元に戻せなくなったら `None`。
    pub fn announce(&mut self, burst: Option<Burst>, cx: &mut Context<Self>) {
        if burst.is_none() && self.notice.is_none() {
            return;
        }
        self.notice = burst.map(|burst| {
            let expiry = cx.spawn(async move |view, cx| {
                cx.background_executor().timer(NOTICE_TIME).await;
                // 失敗するのは、終了中だけ。
                let _ = view.update(cx, |view, cx| view.announce(None, cx));
            });
            Notice {
                burst,
                since: Instant::now(),
                _expiry: expiry,
            }
        });
        // 後ろで待っていた札は、今出たことにする。
        self.update = self.update.map(|_| Instant::now());
        cx.notify();
    }

    /// 更新があることを知らせる札を出すか、なくす。もう出ていれば、そのままにする。
    pub fn offer_update(&mut self, is_offered: bool, cx: &mut Context<Self>) {
        if self.update.is_some() != is_offered {
            self.update = is_offered.then(Instant::now);
            cx.notify();
        }
    }

    /// 今出している札の中身と、出した時刻。
    fn news(&self) -> Option<(News, Instant)> {
        match &self.notice {
            Some(notice) => Some((News::Changed(notice.burst), notice.since)),
            None => Some((News::Update, self.update?)),
        }
    }

    /// 札が出たばかりで、下のタイルを押すつもりの指かもしれないか。
    fn is_sudden(&self) -> bool {
        self.news()
            .is_some_and(|(_, since)| since.elapsed() < SUDDEN)
    }

    /// ドックの帯が、ウィンドウのどこにあるかを決める。
    pub fn set_strip(
        &mut self,
        edge: Edge,
        thickness: DevicePixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.strip != (edge, thickness) {
            // 触れている指の下で、タイルが動く。
            self.cancel_touch(window, cx);
            self.strip = (edge, thickness);
            cx.notify();
        }
    }

    /// 明るさを変えるモニターを決める。画面に並べる順。
    pub fn set_targets(&mut self, targets: Vec<Target>, cx: &mut Context<Self>) {
        self.live
            .update(cx, |live, cx| live.set_targets(targets, cx));
    }

    /// ドックのあるモニターと、その中のドックの場所を決める。隠れたら `None`。
    pub fn set_place(&mut self, place: Option<(PhysRect, PhysRect)>, cx: &mut Context<Self>) {
        if self.wallpaper.place != place {
            self.wallpaper.place = place;
            self.follow_wallpaper(cx);
            cx.notify();
        }
    }

    /// ガラスなら、今のモニターのデスクトップの絵を受け取り、テーマに合わせる。
    fn follow_wallpaper(&mut self, cx: &mut Context<Self>) {
        let theme = self.theme;
        let place = self.wallpaper.place;
        let Some((screen, _)) = place.filter(|_| theme.material == Material::Glass) else {
            self.wallpaper = Backdrop {
                place,
                ..Backdrop::default()
            };
            return;
        };
        if !self.is_visible {
            // 前の絵は残しておく。出たときに、すぐ使える。
            self.wallpaper.made = None;
            self.wallpaper.mirror = None;
            return;
        }
        let made = (screen, theme.background, theme.is_dark());
        let last = self.wallpaper.made.replace(made);
        if last == Some(made) {
            return;
        }
        let made_for = (screen, theme.is_dark());
        let scene = self.wallpaper.scene.take();
        // 明暗の違う絵の上では、文字を読めない。
        self.wallpaper.scene = scene.filter(|scene| scene.made_for == made_for);
        self.wallpaper.opened = None;
        let (sender, scenes) = async_channel::unbounded();
        let mut painter = Painter::new(screen, theme);
        // 前のものが止まってから、始める。
        self.wallpaper.mirror = None;
        self.wallpaper.mirror = Mirror::start(screen, backdrop::size(screen), move |picture| {
            let (scene, wait) = painter.paint(picture);
            if let Some(scene) = scene {
                // 受け手がなくなるのは、やめるときだけ。
                let _ = sender.try_send(scene);
            }
            wait
        })
        .inspect_err(|error| log::error!("デスクトップの絵を受け取れません: {error}"))
        .ok();
        self.wallpaper.receiving = Some(cx.spawn(async move |view, cx| {
            while let Ok(scene) = scenes.recv().await {
                // 失敗するのは、終了中だけ。
                let _ = view.update(cx, |view, cx| {
                    view.wallpaper.scene = Some(Arc::new(scene));
                    cx.notify();
                });
            }
        }));
    }

    /// ウィンドウの左上から数えた、モニターの場所。ドックが出ていなければ `None`。
    fn screen(&self, window: &Window) -> Option<Bounds<Pixels>> {
        let (screen, dock) = self.wallpaper.place?;
        let length = |physical: i32| px(physical as f32 / window.scale_factor());
        // ウィンドウは、モニターの端に付いているとは限らない。タスクバーの上に積まれることがある。
        let shift = point(
            length(dock.left - screen.left),
            length(dock.top - screen.top),
        );
        Some(Bounds::new(
            self.areas(window).dock.origin - shift,
            size(length(screen.width()), length(screen.height())),
        ))
    }

    /// `area` に止まっている画面の後ろに見える `scene`。
    fn behind(
        &self,
        scene: Option<&Arc<Scene>>,
        area: Bounds<Pixels>,
        window: &Window,
    ) -> Option<Behind> {
        let screen = self.screen(window)?;
        Some(Behind {
            scene: scene?.clone(),
            screen: screen.size,
            corner: area.origin - screen.origin,
        })
    }

    /// ダッシュボードの板。`area` は、ウィンドウの中での場所。
    ///
    /// ガラスでも、後ろにあるほかのウィンドウは見せずに、デスクトップの絵を敷く。
    fn panel(&self, area: Bounds<Pixels>, image: Option<Arc<RenderImage>>, window: &Window) -> Div {
        let panel = placed(area).overflow_hidden().bg(self.theme.board());
        let Some((screen, image)) = self.screen(window).zip(image) else {
            return panel;
        };
        let pixel = px(backdrop::SCALE as f32 / window.scale_factor());
        let place = (screen - area.origin).dilate(pixel);
        panel.child(
            img(image)
                .absolute()
                .left(place.left())
                .top(place.top())
                .w(place.size.width)
                .h(place.size.height)
                .object_fit(ObjectFit::Fill),
        )
    }

    /// 縁を引いて変えられる厚さの範囲と、今の厚さ。
    pub fn set_thickness(&mut self, thickness: u32, limits: RangeInclusive<u32>) {
        self.thickness = (thickness, limits);
    }

    /// ほかのプロセスから「カレンダーを今すぐ読んで」を受け取った。
    pub fn refresh_calendars(&mut self, cx: &mut Context<Self>) {
        self.live.update(cx, |live, cx| live.refresh_calendars(cx));
    }

    /// ドックが画面に出たか、隠れたことを知らせる。
    pub fn set_visible(&mut self, is_visible: bool, cx: &mut Context<Self>) {
        if self.is_visible != is_visible {
            self.is_visible = is_visible;
            self.follow_live(cx);
            self.follow_wallpaper(cx);
            cx.notify();
        }
    }

    /// ダッシュボードの板を動かし始める。閉じ終わったら、`DashboardClosed` を送る。
    ///
    /// 指で開き始めた板なら、もう向きが合っているので、指で持ったままになる。
    pub fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        let is_touched = self.dashboard().is_some_and(|dashboard| {
            // 音量をなぞっている指は、画面の `is_touched` に入らない。
            let is_followed = self.finger.iter().any(|(_, deck)| deck == dashboard);
            is_followed || dashboard.read(cx).is_touched()
        });
        let is_closing = !open && (is_touched || self.panel.is_held());
        if is_closing || self.resize.is_some() {
            self.cancel_touch(window, cx);
        }
        self.panel
            .turn(if open { OPEN } else { CLOSED }, self.animation);
        cx.notify();
    }

    /// 開いているか、開く途中か、板を指で持っている。
    fn is_open(&self) -> bool {
        self.panel.target() == OPEN
    }

    /// ダッシュボードの板が、少しでも見えているか。
    fn shows_panel(&self) -> bool {
        self.is_open() || self.panel.is_moving()
    }

    fn dashboard(&self) -> Option<&Entity<Deck>> {
        self.decks.as_ref()?.dashboard.as_ref()
    }

    /// 板とページを、今描くコマまで動かす。
    fn advance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let panel = self.panel.advance(now);
        let mut is_moving = panel == Progress::Moving;
        for deck in self.decks.iter().flat_map(Decks::iter) {
            is_moving |= deck.update(cx, |deck, _| deck.advance(now));
        }
        let is_smooth = self.is_smooth;
        is_moving |= self.live.update(cx, |live, _| live.advance(now, is_smooth));
        if is_moving {
            window.request_animation_frame();
        }
        if panel == Progress::Arrived && !self.is_open() {
            self.send(AppEvent::DashboardClosed);
        }
        if !self.waiting.is_empty() && !self.is_unsettled(cx) {
            // GPUI は、最後に描いた画面からタイルを探す。このコマを描いたあとで渡す。
            cx.on_next_frame(window, |view, window, cx| {
                for touch in mem::take(&mut view.waiting) {
                    view.press(touch, false, window, cx);
                }
                if view.finger.is_none() {
                    view.live.update(cx, Live::let_go);
                }
            });
        }
        self.follow_live(cx);
        self.follow_track(cx);
    }

    /// 再生位置のバーが見えていて、進んでいれば、次の秒で描き直す。
    fn follow_track(&mut self, cx: &mut Context<Self>) {
        let dashboard = self.dashboard().filter(|_| self.shows_panel());
        let dock = self.decks.as_ref().map(|decks| &decks.dock);
        let mut decks = dock.into_iter().chain(dashboard);
        let is_shown = self.is_visible && decks.any(|deck| deck.read(cx).shows_media());
        let next = self.player.playhead.next_second(SystemTime::now());
        self.ticking = next
            .filter(|_| is_shown)
            .map(|next| Self::redraw_in(next, cx));
    }

    /// `time` が過ぎたら、描き直す。
    fn redraw_in(time: Duration, cx: &Context<Self>) -> Task<()> {
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(time).await;
            // 失敗するのは、終了中だけ。
            let _ = view.update(cx, |_, cx| cx.notify());
        })
    }

    /// 今見えているウィジェットの値だけを読むようにする。
    fn follow_live(&self, cx: &mut Context<Self>) {
        let mut needs = Needs::default();
        if let Some(decks) = &self.decks {
            let is_awake = self.is_visible;
            let shows_panel = is_awake && self.shows_panel();
            decks
                .dock
                .update(cx, |dock, _| dock.pictures.is_awake = is_awake);
            if let Some(dashboard) = &decks.dashboard {
                dashboard.update(cx, |deck, _| deck.pictures.is_awake = shows_panel);
            }
        }
        if let Some(decks) = self.decks.as_ref().filter(|_| self.is_visible) {
            decks.dock.read(cx).add_needs(&mut needs);
            let dashboard = decks.dashboard.as_ref().filter(|_| self.shows_panel());
            if let Some(dashboard) = dashboard {
                dashboard.read(cx).add_needs(&mut needs);
            }
        }
        self.live.update(cx, |live, cx| live.follow(needs, cx));
    }

    /// 指が触れている画面が、まだ動いているか。
    fn is_unsettled(&self, cx: &Context<Self>) -> bool {
        self.decks.iter().flat_map(Decks::iter).any(|deck| {
            let on_panel = self.dashboard() == Some(deck);
            let deck = deck.read(cx);
            deck.is_touched() && (deck.slide.is_moving() || on_panel && self.panel.is_moving())
        })
    }

    /// 画面が受け取った操作で、音量を変える。
    fn control(&mut self, control: &Control, cx: &mut Context<Self>) {
        match control {
            Control::Mute(line) => self.live.update(cx, |live, cx| {
                live.toggle_mute(line.clone(), cx);
            }),
            Control::Open(agent) => self.live.read(cx).open(agent),
            Control::Timer(command) => {
                self.live.update(cx, |live, cx| live.command(*command, cx));
            }
        }
    }

    /// 押したマウスの動きと、離したことを受け取る。何も描かない。
    ///
    /// 押してすぐに離すと、次のコマを描く前に、離した知らせが届く。取りこぼさないように、いつも置いておく。
    fn follow_mouse(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                window.on_mouse_event({
                    let view = view.clone();
                    move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase.capture() {
                            let is_held = event.pressed_button == Some(MouseButton::Left);
                            view.update(cx, |view, cx| {
                                view.move_mouse(event.position, is_held, window, cx)
                            });
                        }
                    }
                });
                let mut has_dragged = false;
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if event.button != MouseButton::Left {
                        return;
                    }
                    if phase.capture() {
                        has_dragged = view.update(cx, |view, cx| {
                            view.release_mouse(event.position, window, cx)
                        });
                    } else if has_dragged {
                        // いちばん手前にあるので、ボタンより先に届く。
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    /// タイルか、その間を押した。
    fn press_mouse(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // 指のタップから作られた通知でも届く。
        if self.is_finger(cx) {
            return;
        }
        self.has_dragged = false;
        let is_busy = self.finger.is_some() && !self.has_mouse();
        // 縁を持ったときにも届く。
        if self.resize.is_some() || is_busy || self.is_touched(cx) {
            return;
        }
        let touch = mouse_touch(TouchPhase::Started, event.position);
        self.start_following(&touch, MOUSE_SLOP, window, cx);
    }

    /// マウスが `at` へ動いた。`is_held` でなければ、離した知らせが届いていない。
    fn move_mouse(
        &mut self,
        at: Point<Pixels>,
        is_held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.resizes_by_mouse() {
            match is_held {
                true => self.pull_edge(at, window, cx),
                false => self.release_edge(true, cx),
            }
            return;
        }
        match (self.has_mouse(), is_held) {
            (false, _) => {}
            // どこで離したかがわからないので、払わなかったことにする。
            (true, false) => self.cancel_touch(window, cx),
            (true, true) => {
                let touch = mouse_touch(TouchPhase::Moved, at);
                let has_swiped = self.swipe(&touch, window, cx);
                self.has_dragged |= has_swiped;
                if let Some((_, deck)) = &self.finger {
                    deck.update(cx, |deck, _| deck.is_dragged = has_swiped);
                }
            }
        }
    }

    /// マウスを `at` で離した。払っていたら `true`。
    fn release_mouse(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_finger(cx) {
            return false;
        }
        if self.resizes_by_mouse() {
            self.release_edge(true, cx);
        } else if self.has_mouse() {
            self.has_dragged |= self.swipe(&mouse_touch(TouchPhase::Ended, at), window, cx);
            self.let_go(cx);
        }
        mem::take(&mut self.has_dragged)
    }

    /// 縁を、マウスで引いているか。
    fn resizes_by_mouse(&self) -> bool {
        self.resize.as_ref().map(|resize| resize.holder) == Some(Holder::Mouse)
    }

    /// 押したままのマウスを追っているか。
    fn has_mouse(&self) -> bool {
        self.finger
            .as_ref()
            .is_some_and(|(finger, _)| finger.id == MOUSE)
    }

    /// 追っていた指かマウスが、離れた。
    fn let_go(&mut self, cx: &mut Context<Self>) {
        self.finger = None;
        for deck in self.decks.iter().flat_map(Decks::iter) {
            deck.update(cx, |deck, _| deck.is_dragged = false);
        }
        self.live.update(cx, Live::let_go);
        cx.notify();
    }

    /// ホイールを回した所にある画面のページを変える。一覧の上では、一覧が先に受け取る。
    fn turn_wheel(&mut self, event: &ScrollEvent, window: &Window, cx: &mut Context<Self>) {
        let is_used = self.swipe.wheel && event.source != ScrollSource::Touch;
        if !is_used || self.finger.is_some() || self.is_touched(cx) {
            return;
        }
        let main = |delta: Point<f32>| match delta.x.abs() > delta.y.abs() {
            true => (0, delta.x),
            false => (1, delta.y),
        };
        let turn = match event.delta {
            // 1目盛りの行の数は、Windows の設定で変わる。
            ScrollDelta::Lines(lines) => {
                let (axis, lines) = main(lines);
                let notch = wheel::notch()[axis].max(1);
                Turn::Notches(lines / notch as f32)
            }
            ScrollDelta::Pixels(moved) => {
                let (_, length) = main(moved.map(Pixels::as_f32));
                Turn::Pixels(px(length))
            }
        };
        let pages = self.wheel.turn(turn, Instant::now());
        let areas = self.areas(window);
        let mut screens = self.screens(areas);
        let under = screens.find(|(_, area)| area.contains(&event.position));
        if let Some(deck) = under.map(|(deck, _)| deck.clone()).filter(|_| pages != 0) {
            deck.update(cx, |deck, cx| deck.slide_by(pages, cx));
        }
    }

    /// 指のタップから作られたマウスの通知を、GPUI が配っているところか。
    fn is_finger(&self, cx: &Context<Self>) -> bool {
        let mut decks = self.decks.iter().flat_map(Decks::iter);
        decks.any(|deck| deck.read(cx).is_finger)
    }

    /// ドックの縁を持てるか。ダッシュボードが見えている間は、縁がない。
    fn has_edge(&self) -> bool {
        self.decks.is_some() && !self.shows_panel() && self.resize.is_none()
    }

    /// `start` で縁を持った。
    fn hold_edge(
        &mut self,
        holder: Holder,
        start: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.has_edge() {
            return;
        }
        // 下のボタンを押していた指でも、離したときに動かさない。
        self.cancel_touch(window, cx);
        let (thickness, limits) = self.thickness.clone();
        let start = resize::depth(self.areas(window).dock, self.strip.0, start);
        self.resize = Some(Resize::new(holder, start, thickness, limits));
        cx.notify();
    }

    fn pull_edge(&mut self, position: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let depth = resize::depth(self.areas(window).dock, self.strip.0, position);
        let Some(resize) = &mut self.resize else {
            return;
        };
        let was_moving = resize.is_moving;
        resize.follow(depth);
        // 押しただけでは、ウィンドウを広げない。離れた知らせが届かないと、モニターを覆ったままになる。
        if resize.is_moving && !was_moving {
            self.send(AppEvent::EdgeHeld);
        }
        cx.notify();
    }

    /// 縁から離れた。`keeps` なら、今の厚さにする。
    fn release_edge(&mut self, keeps: bool, cx: &mut Context<Self>) {
        if let Some(resize) = self.resize.take() {
            let result = resize.result().filter(|_| keeps);
            self.send(AppEvent::EdgeReleased(result));
            cx.notify();
        }
    }

    /// 縁を引いている指なら、`true` を返す。縁に触れただけなら、引けるようになるまで待ち始める。
    fn touch_edge(
        &mut self,
        touch: &TouchEvent,
        primary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let started = touch.phase == TouchPhase::Started;
        if let Some(resize) = &self.resize {
            if !(started && primary) {
                // 引いている間は、ほかの指を使わない。
                if resize.holder == Holder::Finger(touch.id) {
                    match touch.phase {
                        TouchPhase::Started => {}
                        TouchPhase::Moved => self.pull_edge(touch.position, window, cx),
                        TouchPhase::Ended => self.release_edge(true, cx),
                        TouchPhase::Cancelled => self.release_edge(false, cx),
                    }
                }
                return true;
            }
            // ほかに触れている指がないのに、まだ持っている。離れた知らせが届いていない。
            self.cancel_touch(window, cx);
        }
        if started {
            // 2本目の指では、待たない。1本目を待っていれば、そのまま続ける。
            if primary || !self.is_touched(cx) && self.hold.is_none() {
                let grip = resize::touch_grip(self.areas(window).dock, self.strip.0);
                let can_hold = self.has_edge() && grip.contains(&touch.position);
                self.hold = can_hold.then(|| self.wait_to_hold(touch, window, cx));
            }
        } else if let Some(hold) = &mut self.hold
            && hold.finger == touch.id
        {
            hold.at = touch.position;
            let has_moved = (hold.at - hold.start).magnitude() >= SLOP;
            if touch.phase != TouchPhase::Moved || has_moved {
                self.hold = None;
            }
        }
        false
    }

    fn wait_to_hold(&self, touch: &TouchEvent, window: &Window, cx: &Context<Self>) -> Hold {
        let (finger, start) = (touch.id, touch.position);
        let wait = cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(resize::HOLD).await;
            // 失敗するのは、終了中だけ。
            let _ = view.update_in(cx, |view, window, cx| {
                // 待つ間に転がった分は、引いた長さに数えない。
                if let Some(at) = view.hold.as_ref().map(|hold| hold.at) {
                    view.hold_edge(Holder::Finger(finger), at, window, cx);
                }
            });
        });
        Hold {
            finger,
            start,
            at: start,
            _wait: wait,
        }
    }

    /// 札を押した。
    fn press_plate(&mut self, plate: Plate, cx: &mut Context<Self>) {
        match plate {
            Plate::Alarm => self
                .live
                .update(cx, |live, cx| live.command(Command::Stop, cx)),
            Plate::Notice(zone) => {
                let act = match self.news() {
                    Some((News::Changed(_), _)) => {
                        self.announce(None, cx);
                        AppEvent::UndoAssistant
                    }
                    Some((News::Update, _)) => {
                        self.offer_update(false, cx);
                        self.send(AppEvent::UpdateClosed);
                        AppEvent::OpenSettings(Some(Source::Update))
                    }
                    None => return,
                };
                if zone == Zone::Act {
                    self.send(act);
                }
            }
        }
    }

    /// `position` にある札。
    fn plate_at(&self, position: Point<Pixels>, window: &Window, cx: &App) -> Option<Plate> {
        self.decks.as_ref()?;
        let dock = self.areas(window).dock;
        if self.live.read(cx).unseen_alarm().is_some() {
            return timer::notice(dock)
                .contains(&position)
                .then_some(Plate::Alarm);
        }
        self.news()?;
        let zone = notice::Layout::fit(dock).zone(position)?;
        Some(Plate::Notice(zone))
    }

    /// 札を押している指なら、`true` を返す。その指は、下のタイルに渡さない。
    fn touch_plate(
        &mut self,
        touch: &TouchEvent,
        primary: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let touched = self.plate_at(touch.position, window, cx);
        if touch.phase == TouchPhase::Started {
            if self.is_sudden() && matches!(touched, Some(Plate::Notice(_))) {
                return true;
            }
            // ほかに触れている指がなければ、前の指の終わりが届いていない。
            if primary || self.plate_finger.is_none() {
                self.plate_finger = touched.map(|plate| (touch.id, plate));
                cx.notify();
            }
            return touched.is_some();
        }
        let Some((_, plate)) = self.plate_finger.filter(|(finger, _)| *finger == touch.id) else {
            return false;
        };
        if touch.phase != TouchPhase::Moved {
            self.plate_finger = None;
            cx.notify();
        }
        // 触れたところから外れて離したら、やめたことにする。
        if touch.phase == TouchPhase::Ended && touched == Some(plate) {
            self.press_plate(plate, cx);
        }
        true
    }

    fn send(&self, event: AppEvent) {
        // 受け手がなくなるのは、終了するときだけ。
        let _ = self.events.try_send(event);
    }

    fn areas(&self, window: &Window) -> Areas {
        let (edge, thickness) = self.strip;
        let thickness = px(thickness.0 as f32 / window.scale_factor());
        Areas::split(window.viewport_size(), edge, thickness)
    }

    /// 再生中の曲を、届いた `now` に変える。
    pub fn play(&mut self, now: Option<(NowPlaying, Remote)>, cx: &mut Context<Self>) {
        let was_held = self.player.playhead.is_held();
        self.player.update(now);
        if was_held && !self.player.playhead.is_held() {
            // なぞっている間に、曲が変わった。残りの動きで、次の曲を動かさない。
            self.slider = None;
        }
        if !self.player.has_old_artwork() {
            self.old_artwork = None;
        } else if self.old_artwork.is_none() {
            // 残している間に届いた知らせでは、延ばさない。
            self.old_artwork = Some(cx.spawn(async move |view, cx| {
                cx.background_executor().timer(OLD_ARTWORK_TIME).await;
                // 失敗するのは、終了中だけ。
                let _ = view.update(cx, |view, cx| {
                    view.player.drop_old_artwork();
                    view.old_artwork = None;
                    view.show_player(cx);
                });
            }));
        }
        self.show_player(cx);
    }

    fn show_player(&self, cx: &mut Context<Self>) {
        for deck in self.decks.iter().flat_map(Decks::iter) {
            let player = self.player.clone();
            deck.update(cx, |deck, cx| deck.set_player(player, cx));
        }
    }

    pub fn touch(
        &mut self,
        touch: TouchEvent,
        primary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.touch_plate(&touch, primary, window, cx)
            || self.touch_edge(&touch, primary, window, cx)
        {
            return;
        }
        if touch.phase == TouchPhase::Started {
            if self.has_mouse() {
                self.cancel_touch(window, cx);
            }
            // 追う指は、2つの画面を合わせて1本だけ。
            if self.is_touched(cx) {
                if !primary {
                    return;
                }
                // 追っている指があるのに primary なら、その指の終わりが届いていない。
                self.cancel_touch(window, cx);
            }
            self.start_following(&touch, SLOP, window, cx);
        } else {
            let finger = self.finger.as_ref().map(|(finger, _)| finger.id);
            let is_over = matches!(touch.phase, TouchPhase::Ended | TouchPhase::Cancelled)
                && finger == Some(touch.id);
            let has_swiped = self.swipe(&touch, window, cx);
            if !has_swiped {
                self.press(touch, primary, window, cx);
            }
            // 待たせている通知を渡すまで、並びを変えない。変えると、触れたものと違うものを押す。
            if is_over && self.waiting.is_empty() {
                self.live.update(cx, Live::let_go);
            }
            return;
        }
        self.press(touch, primary, window, cx);
    }

    /// `touch` で始めた指かマウスを、追い始める。
    fn start_following(
        &mut self,
        touch: &TouchEvent,
        slop: f64,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.slider = self.find_slider(touch, window, cx);
        self.list = self.find_list(touch, window, cx);
        self.finger = self.find_finger(touch, slop, window, cx);
        if self.finger.is_some() {
            self.live.update(cx, |live, _| live.press());
        }
    }

    /// ドックと、開いているダッシュボードの、止まったあとの場所。
    fn screens(&self, areas: Areas) -> impl Iterator<Item = (&Entity<Deck>, Bounds<Pixels>)> {
        // 閉じ始めたら、新しい指を受けない。
        let dashboard = self.dashboard().zip(areas.dashboard);
        let dashboard = dashboard.filter(|_| self.is_open());
        let dock = self.decks.as_ref().map(|decks| (&decks.dock, areas.dock));
        dock.into_iter().chain(dashboard)
    }

    /// マウスで引ける、ドックの縁。何も描かない。
    fn edge_grip(&self, dock: Bounds<Pixels>, cx: &Context<Self>) -> impl IntoElement + use<> {
        let edge = self.strip.0;
        let cursor = match edge.is_vertical() {
            true => CursorStyle::ResizeLeftRight,
            false => CursorStyle::ResizeUpDown,
        };
        placed(resize::grip(dock, edge))
            .id("edge")
            .cursor(cursor)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &MouseDownEvent, window, cx| {
                    // 指は、押したままにしたときだけ。
                    if !view.is_finger(cx) {
                        view.hold_edge(Holder::Mouse, event.position, window, cx);
                    }
                }),
            )
    }

    /// `touch` で触れ始めた、音量か明るさの帯か、再生位置のバー。
    fn find_slider(
        &self,
        touch: &TouchEvent,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Slider> {
        let (deck, area) = self
            .screens(self.areas(window))
            .find(|(_, area)| area.contains(&touch.position))?;
        let position = touch.position - area.origin;
        let values = self.live.read(cx).values();
        if let Some((tile, width)) = deck.read(cx).track_at(position, area.size) {
            return Some(Slider::Track(tile, width));
        }
        let (dial, width) = deck.read(cx).slider_at(position, area.size, values)?;
        Some(Slider::Dial(dial, width))
    }

    /// `touch` で触れ始めた、送れる一覧。
    fn find_list(&self, touch: &TouchEvent, window: &Window, cx: &Context<Self>) -> Option<List> {
        let (deck, area) = self
            .screens(self.areas(window))
            .find(|(_, area)| area.contains(&touch.position))?;
        let values = self.live.read(cx).values();
        deck.read(cx)
            .list_at(touch.position - area.origin, area.size, values)
    }

    /// `touch` で触れ始めた指。どの画面でもない所なら `None`。
    fn find_finger(
        &self,
        touch: &TouchEvent,
        slop: f64,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<(Finger, Entity<Deck>)> {
        let areas = self.areas(window);
        let (deck, _) = self
            .screens(areas)
            .find(|(_, area)| area.contains(&touch.position))?;
        let allowed = Swipe {
            pages: self.swipe.pages && deck.read(cx).has_other_pages(),
            dashboard: self.swipe.dashboard
                && self.dashboard().is_some()
                && areas.dashboard.is_some(),
            ..self.swipe
        };
        let under = match (&self.slider, &self.list) {
            (Some(_), _) => Under::Slider,
            (None, Some(_)) => Under::List,
            (None, None) => Under::Nothing,
        };
        let finger = Finger::new(touch, self.strip.0, allowed, under, slop, Instant::now());
        Some((finger, deck.clone()))
    }

    /// 払っている指なら、ページか板を動かして `true` を返す。タップかもしれない間は `false`。
    fn swipe(&mut self, touch: &TouchEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((finger, deck)) = &mut self.finger else {
            return false;
        };
        if finger.id != touch.id {
            return false;
        }
        if touch.phase == TouchPhase::Cancelled {
            self.cancel_touch(window, cx);
            return true;
        }
        let (deck, now) = (deck.clone(), Instant::now());
        let swipe = finger.follow(touch, now);
        let released = touch.phase == TouchPhase::Ended;
        if released {
            self.finger = None;
        }
        let Some(swipe) = swipe else {
            return false;
        };
        let is_followed = {
            let deck = deck.read(cx);
            deck.slide.is_held()
                || deck.is_scrolling()
                || self.live.read(cx).is_sliding()
                || self.player.playhead.is_held()
        };
        if !self.panel.is_held() && !is_followed {
            // 払い始めたので、押していたボタンは動かさない。
            self.waiting.clear();
            deck.update(cx, |deck, cx| deck.cancel_touch(window, cx));
        }
        let (edge, areas) = (self.strip.0, self.areas(window));
        match (swipe.axis, areas.dashboard) {
            (Axis::Dashboard, Some(area)) => {
                self.drag_panel(swipe.travel, swipe.axis.length(edge, area.size));
                if released {
                    self.panel.release(swipe.speed, self.animation, now);
                    self.report_closing();
                }
                cx.notify();
            }
            (Axis::Dashboard, None) => {}
            (Axis::Slider, _) => match self.slider {
                Some(Slider::Dial(ref dial, width)) => self.live.update(cx, |live, cx| {
                    if !live.is_sliding() {
                        live.hold(dial.clone());
                    }
                    live.slide(swipe.travel / width, cx);
                }),
                Some(Slider::Track(tile, width)) => {
                    let time = SystemTime::now();
                    self.player.playhead.drag(swipe.travel / width, time);
                    if released {
                        self.seek(tile, &deck, time, cx);
                    }
                    self.show_player(cx);
                    cx.notify();
                }
                None => {}
            },
            (Axis::List, _) => {
                if let Some(list) = &self.list {
                    let speed = released.then_some(swipe.speed);
                    deck.update(cx, |deck, cx| deck.scroll(list, swipe.travel, speed, cx));
                }
            }
            // ドックもダッシュボードも、ページの並ぶ向きには、ウィンドウの端から端まである。
            (Axis::Pages, _) => deck.update(cx, |deck, cx| {
                deck.drag(swipe.travel, swipe.axis.length(edge, areas.dock.size), cx);
                if released {
                    deck.release(swipe.speed, now, cx);
                }
            }),
        }
        true
    }

    /// なぞって決めた位置を、再生中のアプリに送る。`tile` は、なぞったタイル。
    fn seek(
        &mut self,
        tile: TileId,
        deck: &Entity<Deck>,
        time: SystemTime,
        cx: &mut Context<Self>,
    ) {
        let position = self.player.playhead.drop_at(time);
        if let Some((position, remote)) = position.zip(self.player.remote()) {
            let sent = action::seek(remote.clone(), position, cx);
            deck.update(cx, |_, cx| Deck::report(tile, sent, cx));
            // 止まっている曲でも、アプリが動かなければ、元の位置に戻す。
            Self::redraw_in(SEEKING, cx).detach();
        }
    }

    /// 板を、指で持ってから `travel` 進んだ所へ動かす。`length` は、開き切るまでの長さ。
    fn drag_panel(&mut self, travel: Pixels, length: Pixels) {
        if !self.panel.is_held() {
            let from = self.panel.target();
            if from == CLOSED {
                self.send(AppEvent::DashboardSwiped(true));
                self.panel.turn(OPEN, self.animation);
            }
            self.panel.grab(from, OPEN, length);
        }
        self.panel.drag(travel);
    }

    /// 指から離れた板が閉じるなら、知らせる。
    fn report_closing(&self) {
        if !self.is_open() {
            self.send(AppEvent::DashboardSwiped(false));
        }
    }

    /// 押下表示と GPUI に、指の通知を渡す。触れている画面が動いていれば、止まるまで待たせる。
    fn press(
        &mut self,
        touch: TouchEvent,
        primary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let started = touch.phase == TouchPhase::Started;
        if !started && (!self.waiting.is_empty() || self.is_unsettled(cx)) {
            self.waiting.push(touch);
            return;
        }
        let values = &self.live.read(cx).values().clone();
        // 板が動いている間も、止まったあとの場所で、どのタイルかを決める。
        for (deck, area) in self.screens(self.areas(window)) {
            // 触れ始めた画面だけが、その指を離すまで追う。
            if !started || area.contains(&touch.position) {
                let touch = touch.clone();
                deck.update(cx, |deck, cx| {
                    deck.touch(touch, primary, area, values, window, cx)
                });
            }
        }
    }

    fn is_touched(&self, cx: &Context<Self>) -> bool {
        let mut decks = self.decks.iter().flat_map(Decks::iter);
        self.panel.is_held()
            || self.live.read(cx).is_sliding()
            || self.player.playhead.is_held()
            || decks.any(|deck| deck.read(cx).is_touched())
    }

    /// 触れていたタイルが見えなくなるときに、進行中の指を中断する。払っていたものは、元の位置へ戻す。
    pub fn cancel_touch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finger = None;
        self.slider = None;
        self.list = None;
        self.hold = None;
        self.release_edge(false, cx);
        self.waiting.clear();
        self.live.update(cx, Live::let_go);
        if self.player.playhead.let_go() {
            self.show_player(cx);
        }
        if self.panel.is_held() {
            self.panel.put_back(self.animation, Instant::now());
            self.report_closing();
        }
        for deck in self.decks.iter().flat_map(Decks::iter) {
            deck.update(cx, |deck, cx| {
                deck.is_dragged = false;
                deck.cancel_touch(window, cx);
            });
        }
        cx.notify();
    }
}

/// `at` にあるマウスを、指の通知の形にしたもの。
fn mouse_touch(phase: TouchPhase, at: Point<Pixels>) -> TouchEvent {
    TouchEvent {
        id: MOUSE,
        phase,
        position: at,
        ..Default::default()
    }
}

/// 設定を一度も読めていないときに、タイルの代わりに出す画面。
fn error_screen(error: SharedString, theme: &Theme) -> Div {
    div()
        .size_full()
        .bg(theme.background)
        .p(MARGIN)
        .flex()
        .flex_col()
        .justify_center()
        .gap_3()
        .child(div().text_size(px(20.)).child(error))
        .child(
            div()
                .text_size(px(16.))
                .text_color(theme.muted)
                .child(text::app::fix_to_show()),
        )
}

/// ドックの下の端に重ねる、誤りの帯。下のタイルを押せるように、入力を受け取る要素を使わない。
fn error_band(error: SharedString, theme: &Theme) -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .px(MARGIN)
        .py_1()
        .bg(theme.error)
        .text_size(px(14.))
        .line_height(relative(1.3))
        .child(error)
}

impl Render for DockView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.advance(window, cx);
        let (areas, scale) = (self.areas(window), window.scale_factor());
        self.wallpaper.follow_panel(self.shows_panel());
        let opened = self.wallpaper.opened.as_ref();
        let (edge, theme) = (self.strip.0, &self.theme);
        let values = &self.live.read(cx).values().clone();
        let failure = self.failure.as_ref().map(|(message, _)| message.clone());
        let error = self
            .error
            .clone()
            .or(failure)
            .map(|error| match self.decks {
                Some(_) => placed(areas.dock).child(error_band(error, theme)),
                None => error_screen(error, theme),
            });
        let dock = self.decks.as_ref().map(|decks| {
            let behind = self.behind(self.wallpaper.scene.as_ref(), areas.dock, window);
            let page = decks.dock.update(cx, |deck, cx| {
                deck.page_at(areas.dock, behind, edge, scale, values, cx)
            });
            // ウィンドウの背景は透明なので、ドックとダッシュボードを、それぞれ塗る。ガラスなら塗らずに、
            // 本物のデスクトップを見せる。
            page.when(theme.material != Material::Glass, |page| {
                page.bg(theme.background)
            })
        });
        let guide = self.resize.as_ref().map(|resize| {
            resize::guide(areas.dock, edge, resize.to, window.viewport_size(), theme)
        });
        let alarm = self.live.read(cx).unseen_alarm();
        let alarm = alarm.filter(|_| dock.is_some()).map(|length| {
            timer::alarm(areas.dock, &length, theme)
                .id("alarm")
                .occlude()
                .on_click(cx.listener(|view, _, _, cx| {
                    // 指は `touch_plate` が見る。ここに届くのは、札が出る前から触れていた指。
                    if !view.is_finger(cx) {
                        view.press_plate(Plate::Alarm, cx);
                    }
                }))
        });
        let news = self.news().filter(|_| dock.is_some() && alarm.is_none());
        let notice = news.map(|(news, _)| {
            let layout = notice::Layout::fit(areas.dock);
            let pressed = self.plate_finger.and_then(|(_, plate)| match plate {
                Plate::Notice(zone) => Some(zone),
                Plate::Alarm => None,
            });
            notice::draw(&layout, news, pressed, theme)
                .id("notice")
                .occlude()
                .on_click(cx.listener(|view, event: &ClickEvent, window, cx| {
                    let ClickEvent::Mouse(click) = event else {
                        return;
                    };
                    let is_sudden = view.is_sudden();
                    let [pressed, released] = [click.down.position, click.up.position]
                        .map(|position| view.plate_at(position, window, cx));
                    // 押したところから外れて離したら、やめたことにする。
                    if let Some(plate) = released.filter(|_| pressed == released && !is_sudden)
                        && !view.is_finger(cx)
                    {
                        view.press_plate(plate, cx);
                    }
                }))
        });
        let dashboard = self.dashboard().zip(areas.dashboard);
        let dashboard = dashboard.filter(|_| self.shows_panel());
        let dashboard = dashboard.map(|(deck, area)| {
            let panel = Panel::new(area, edge, self.panel.position(), scale);
            let behind = self.behind(opened.map(|(scene, _)| scene), area, window);
            let page = deck.update(cx, |deck, cx| {
                deck.page_at(panel.page, behind, edge, scale, values, cx)
            });
            let board = opened.map(|(_, board)| board.clone());
            self.panel(panel.visible, board, window).child(page)
        });
        div()
            .relative()
            .size_full()
            .text_color(theme.text)
            .font_family(theme.face.name)
            .id("dock")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event, window, cx| view.press_mouse(event, window, cx)),
            )
            .on_scroll(cx.listener(|view, event, window, cx| view.turn_wheel(event, window, cx)))
            // ページの点が、縁の中に入る辺がある。点を先に押せるように、下に敷く。
            .children(self.has_edge().then(|| self.edge_grip(areas.dock, cx)))
            .children(dashboard)
            .children(dock)
            .children(alarm)
            .children(notice)
            .children(guide)
            .children(error)
            .child(self.follow_mouse(cx))
    }
}
