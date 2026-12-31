//! 設定画面の状態と、枠。

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use async_channel::Sender;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Div, FocusHandle, InteractiveElement as _,
    IntoElement, Orientation, ParentElement as _, Pixels, Point, Render, Role, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window,
    actions, div, prelude::FluentBuilder as _, px,
};
use gpui_kit::{
    base::Button,
    component::{
        input::Escape,
        scroll::ScrollableElement as _,
        select::{SelectEvent, SelectState},
    },
};

use super::{
    Event,
    about::Reference,
    assistant::Client,
    board::{Boards, Turned},
    button,
    calendars::Calendars,
    changed,
    finger::{self, Motion},
    fonts::Fonts,
    general,
    look::Picker,
    parts::{self, Choices, Knob},
    style::{self, TOUCHABLE},
    themes::Themes,
    update::Updates,
    whole,
};
use crate::{
    config::{
        self, Board, Change, Config, ConfigError, Editor, Key, KeyChord, Look, MonitorSelector,
        Paint, Plugin,
    },
    platform::{
        autostart,
        key_recorder::{KeyRecorder, Pressed},
        language, launch, monitors, motion, package,
        settings_window::WindowEvent,
    },
    surface::Topology,
    text::{self, Language},
    widgets::source::{self, Source},
};

actions!(settings, [Undo, Redo, Paste]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    General,
    Look,
    Board(Board),
    /// 予定を出すカレンダー。
    Events,
    /// 追加機能。
    Plugins,
    /// このアプリについて。
    About,
}

impl Page {
    /// 左の一覧に出す順。
    pub const ALL: [Self; 7] = [
        Self::General,
        Self::Look,
        Self::Board(Board::Dock),
        Self::Board(Board::Dashboard),
        Self::Events,
        Self::Plugins,
        Self::About,
    ];

    /// 左の一覧に出す名前。
    pub fn label(self) -> &'static str {
        match self {
            Self::General => text::view::general(),
            Self::Look => text::view::look(),
            Self::Board(Board::Dock) => text::view::dock(),
            Self::Board(Board::Dashboard) => text::view::dashboard(),
            Self::Events => text::view::events(),
            Self::Plugins => text::view::plugins(),
            Self::About => text::view::about(),
        }
    }

    pub fn of(source: Source) -> Self {
        match source {
            Source::Calendars => Self::Events,
            Source::Plugins => Self::Plugins,
            // 画像は、そのタイルの設定で選ぶ。
            Source::Pictures => Self::Board(Board::Dock),
            Source::Update => Self::About,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Look => "look",
            Self::Board(Board::Dock) => "dock",
            Self::Board(Board::Dashboard) => "dashboard",
            Self::Events => "events",
            Self::Plugins => "plugins",
            Self::About => "about",
        }
    }
}

/// 書けなかった理由を出す所。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Autostart,
    Monitor,
    Language,
    Edge,
    Thickness,
    SwipePages,
    SwipeDashboard,
    Wheel,
    Animation,
    Hotkey,
    File,
    /// テーマの札の下。
    Theme,
    /// 選んでいるテーマの行。
    ChosenTheme,
    /// 今の見た目を取っておく行。
    ThemeName,
    /// テーマを足す行。
    ThemeFile,
    Color(Paint),
    Font,
    Icons,
    Material,
    Radius,
    Gap,
    Smooth,
    /// 並びの見本の下。
    Board,
    PageName,
    /// ページの順番の行。
    PageOrder,
    /// ページを消す行。
    RemovePage,
    /// ボタンの名前。
    Label,
    Icon,
    /// ボタンを押したとき。
    Action,
    /// ボタンの開くものと、引数。
    Target,
    /// ボタンの送るキー。
    Keys,
    /// タイルに出す画像。
    Picture,
    /// カレンダーを足すボタンの横。
    Calendars,
    /// 番号のカレンダーの板。
    Calendar(usize),
    Plugin(Plugin),
    /// AI からの変更。
    Assistant,
    Update,
    /// 「このアプリについて」から開くもの。
    Reference(Reference),
    Undo,
}

/// キーを待っている間の状態。
struct Recording {
    /// 押されたキーを書く所。
    field: Field,
    /// 送るキーとして、押された順。
    typed: Vec<KeyChord>,
    _recorder: KeyRecorder,
}

pub struct Settings {
    events: Sender<Event>,
    editor: Editor,
    /// 最後に読めた設定。一度も読めていなければ、既定の値。
    pub config: Config,
    /// 設定ファイルの誤り。直るまで、これだけを出す。
    error: Option<SharedString>,
    pub problem: Option<(Field, SharedString)>,
    page: Page,
    pub autostart: bool,
    /// 読めなければ `None`。
    topology: Option<Topology>,
    pub monitor: Choices<MonitorSelector>,
    /// `None` は、Windows に合わせること。
    pub language: Choices<Option<Language>>,
    pub thickness: Knob,
    pub radius: Knob,
    pub gap: Knob,
    pub themes: Themes,
    pub fonts: Fonts,
    /// 色の一覧を出している行。
    pub painting: Option<Paint>,
    pub picker: Picker,
    pub boards: Boards,
    pub calendars: Calendars,
    /// 追加機能をオンにする前に、使えるかを確かめている間だけある。
    pub enabling: Vec<(Plugin, Task<()>)>,
    /// 説明を開いている追加機能。
    pub explained: Option<Field>,
    /// Store から入れたときだけある。
    pub updates: Option<Updates>,
    /// つなぐコマンドを、最後に写した AI。
    pub copied: Option<Client>,
    /// 今のページの、スクロールの位置。ページを変えると、作り直す。
    scroll: ScrollHandle,
    motion: Motion,
    /// キーを待っている間だけある。
    recording: Option<Recording>,
    /// どの部品も選ばれていないときに、キーを受け取る。
    focus: FocusHandle,
    _subscriptions: [Subscription; 4],
}

impl Settings {
    pub fn new(
        path: PathBuf,
        events: Sender<Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut editor = Editor::new(path);
        let loaded = editor.load_or_create();
        let monitor = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let language = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut settings = Self {
            events,
            editor,
            config: Config::default(),
            error: None,
            problem: None,
            page: Page::General,
            autostart: autostart::is_enabled(),
            topology: None,
            thickness: Knob::new(
                0..=0,
                |settings, window, cx| {
                    let thickness = settings.thickness.number(cx);
                    settings.change(Field::Thickness, Change::Thickness(thickness), window, cx);
                },
                window,
                cx,
            ),
            radius: Knob::new(
                Look::RADIUS,
                |settings, window, cx| {
                    let radius = settings.radius.number(cx);
                    settings.change(Field::Radius, Change::Radius(radius), window, cx);
                },
                window,
                cx,
            ),
            gap: Knob::new(
                Look::GAP,
                |settings, window, cx| {
                    let gap = settings.gap.number(cx);
                    settings.change(Field::Gap, Change::Gap(gap), window, cx);
                },
                window,
                cx,
            ),
            themes: Themes::new(window, cx),
            fonts: Fonts::new(window, cx),
            painting: None,
            picker: Picker::new(
                |settings| &mut settings.picker,
                |settings, color, window, cx| {
                    let Some(paint) = settings.painting else {
                        return Ok(());
                    };
                    let field = Field::Color(paint);
                    let change = Change::Color(paint, Some(color));
                    let is_written = settings.change(field, change, window, cx);
                    is_written.then_some(()).ok_or(field)
                },
                window,
                cx,
            ),
            boards: Boards::new(window, cx),
            calendars: Calendars::default(),
            enabling: Vec::new(),
            explained: None,
            updates: package::family().map(|_| Updates::default()),
            copied: None,
            scroll: ScrollHandle::new(),
            motion: Motion::default(),
            recording: None,
            _subscriptions: [
                cx.subscribe_in(&monitor, window, |settings, _, event, window, cx| {
                    let SelectEvent::Confirm(selector) = event;
                    if let Some(selector) = selector.clone() {
                        settings.change(Field::Monitor, Change::Monitor(selector), window, cx);
                    }
                }),
                cx.subscribe_in(&language, window, |settings, _, event, window, cx| {
                    let SelectEvent::Confirm(language) = event;
                    if let Some(language) = *language {
                        settings.change(Field::Language, Change::Language(language), window, cx);
                    }
                }),
                cx.on_focus_lost(window, |settings, window, cx| {
                    settings.focus.focus(window, cx);
                }),
                cx.observe_window_activation(window, |settings, window, cx| {
                    cx.set_reduce_motion(!motion::is_wanted());
                    if !window.is_window_active() {
                        settings.finish_recording(window, cx);
                    }
                }),
            ],
            monitor,
            language,
            focus,
        };
        cx.set_reduce_motion(!motion::is_wanted());
        settings.read_monitors();
        settings.show(loaded, window, cx);
        settings
    }

    pub fn receive(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::FileChanged => {
                self.catch_up(window, cx);
            }
            Event::Pressed(pressed) => self.record(pressed, window, cx),
            Event::Window(WindowEvent::MonitorsChanged) => {
                self.read_monitors();
                self.follow_config(window, cx);
            }
            Event::Window(WindowEvent::PageAsked(page)) => {
                if let Some(source) = Source::from_number(page) {
                    self.turn_to_source(source, window, cx);
                }
            }
            // 画面を更新している間は、GPUI に渡せない。`mod.rs` が、外で渡す。
            Event::Window(WindowEvent::Touch(_)) => {}
        }
    }

    /// `position` にあるつまみの範囲。
    pub fn knob_at(&self, position: Point<Pixels>, cx: &App) -> Option<Bounds<Pixels>> {
        // 重ねて出した一覧の下にある。
        if self.boards.chooser.is_some() {
            return None;
        }
        // 出していないつまみの範囲も、最後に描いたときのまま残っている。
        let knobs: Vec<_> = match self.page {
            Page::Look => [&self.radius, &self.gap]
                .into_iter()
                .chain(self.picker.knobs())
                .collect(),
            Page::Board(board) => {
                let is_whole = self.shown().is_some_and(|shown| shown.tile.is_none());
                let thickness = (is_whole && board == Board::Dock).then_some(&self.thickness);
                let picker = self.boards.tints.shown();
                let colors = picker.into_iter().flat_map(Picker::knobs);
                thickness.into_iter().chain(colors).collect()
            }
            Page::General | Page::Events | Page::Plugins | Page::About => Vec::new(),
        };
        knobs
            .into_iter()
            .map(|knob| knob.area(cx))
            .find(|area| area.contains(&position))
    }

    /// スクロールする所が、惰性が残っていても、止まって見えるか。
    pub fn is_still(&self) -> bool {
        self.motion.is_still(Instant::now())
    }

    /// 今描くコマでの、スクロールの位置を覚える。
    fn follow_scroll(&mut self, cx: &App) {
        let chooser = self.boards.chooser.as_ref();
        let chooser = chooser.map(|chooser| chooser.scroll(cx));
        let scrolls = [&self.scroll, &self.boards.tabs];
        let offsets = scrolls
            .into_iter()
            .chain(&chooser)
            .map(finger::shown_offset);
        self.motion.follow(offsets.collect(), Instant::now());
    }

    /// 並べ替えている画面。ほかのページを見ていれば `None`。
    pub fn board(&self) -> Option<Board> {
        match self.page {
            Page::Board(board) => Some(board),
            Page::General | Page::Look | Page::Events | Page::Plugins | Page::About => None,
        }
    }

    pub fn topology(&self) -> Option<&Topology> {
        self.topology.as_ref()
    }

    /// 画面の読み上げが選んだ部品の範囲 `bounds` を、見える所まで送る。`seen` は、それが見える範囲。
    pub fn reveal(&self, bounds: Bounds<Pixels>, seen: Bounds<Pixels>, cx: &mut Context<Self>) {
        let area = self.scroll.bounds();
        // 左の一覧や、上に残す見本など、スクロールしない所にある。
        let scrolls = area.intersect(&seen) == seen;
        let below = (bounds.bottom() - area.bottom()).max(px(0.));
        let above = (area.top() - bounds.top()).max(px(0.));
        if scrolls && above != below {
            let offset = self.scroll.offset();
            let offset = offset + Point::new(px(0.), if above > px(0.) { above } else { -below });
            self.scroll.set_offset(offset);
            cx.notify();
        }
    }

    fn read_monitors(&mut self) {
        match monitors::topology() {
            Ok(topology) => self.topology = Some(topology),
            Err(error) => log::warn!("モニターを調べられません: {error}"),
        }
    }

    /// ほかのアプリが設定ファイルを書き換えていれば、読み直す。誤りがあれば `false`。
    fn catch_up(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(loaded) = self.editor.sync() {
            self.show(loaded, window, cx);
        }
        self.error.is_none()
    }

    fn show(
        &mut self,
        loaded: Result<Config, ConfigError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_recording(cx);
        self.boards.chooser = None;
        self.themes.forget_removal();
        self.problem = None;
        self.error = match loaded {
            Ok(config) => {
                self.boards.follow(&self.config, &config);
                self.config = config;
                if language::follow(self.config.language) {
                    self.translate(window, cx);
                }
                None
            }
            Err(error) => {
                log::warn!("設定を読めません: {error}");
                Some(error.to_string().into())
            }
        };
        self.follow_config(window, cx);
    }

    /// 言語が変わった。作るときに文を渡した部品を、作り直す。ほかの文は、描くたびに選ぶ。
    fn translate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        gpui_kit::component::set_locale(text::language().key());
        style::apply(cx);
        window.set_window_title(text::app::settings_title());
        self.themes = Themes::new(window, cx);
        self.fonts = Fonts::new(window, cx);
        self.boards = Boards::new(window, cx);
        if self.page == Page::Look {
            self.find_fonts(window, cx);
        }
    }

    /// 部品の値を、`config` に合わせる。
    fn follow_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let config = &self.config;
        let topology = self.topology.as_ref();
        let choices = general::monitor_choices(topology, &config.monitor);
        self.monitor.update(cx, |monitor, cx| {
            monitor.set_items(choices, window, cx);
            monitor.set_selected_value(&config.monitor, window, cx);
        });
        self.language.update(cx, |language, cx| {
            language.set_items(general::language_choices(), window, cx);
            language.set_selected_value(&config.language, window, cx);
        });
        let thickness = whole::thickness_range(config, topology);
        self.thickness.set_range(thickness, window, cx);
        self.thickness.set(config.dock.thickness as f32, window, cx);
        self.radius.set(config.look.radius as f32, window, cx);
        let gaps = *Look::GAP.start()..=config.max_gap();
        self.gap.set_range(gaps, window, cx);
        self.gap.set(config.look.gap as f32, window, cx);
        self.follow_paint(window, cx);
        self.follow_theme(window, cx);
        self.follow_font(window, cx);
        self.follow_calendars(window, cx);
        if self.page == Page::Events {
            self.check_unread_calendars(cx);
        }
        self.follow_choice(window, cx);
    }

    /// 設定ファイルを書き換える。書けなければ、`field` の行に理由を出し、画面を元に戻して `false`。
    pub fn change(
        &mut self,
        field: Field,
        change: Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.catch_up(window, cx) {
            return false;
        }
        self.boards.advice = None;
        match self.editor.apply(&change) {
            Ok(config) => {
                self.show(Ok(config), window, cx);
                true
            }
            Err(error) => {
                self.follow_config(window, cx);
                self.report(field, error.message().to_owned(), cx);
                false
            }
        }
    }

    /// 誤りのある設定ファイルを、最後に使えた中身に戻す。
    fn recover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.editor.recover() {
            Ok(config) => self.show(Ok(config), window, cx),
            Err(error) => self.report(Field::File, error.message().to_owned(), cx),
        }
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go_back(Editor::can_undo, Editor::undo, window, cx);
    }

    fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go_back(Editor::can_redo, Editor::redo, window, cx);
    }

    /// 元に戻すか、やり直して、変わった所のあるページを見せる。
    fn go_back(
        &mut self,
        can: fn(&Editor) -> bool,
        act: fn(&mut Editor) -> Result<Config, ConfigError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.commit(window, cx) || !self.catch_up(window, cx) || !can(&self.editor) {
            return;
        }
        self.boards.advice = None;
        match act(&mut self.editor) {
            Ok(config) => {
                let changed = changed::page(&self.config, &config, self.page);
                self.show(Ok(config), window, cx);
                if let Some((page, index)) = changed {
                    self.open_page(page, window, cx);
                    match index {
                        Some(index) => self.look_at(index, window, cx),
                        // どのページにも効く設定は、タイルを選んでいないときだけ出ている。
                        None if self.board().is_some() => {
                            self.choose(None, window, cx);
                        }
                        None => {}
                    }
                }
            }
            Err(error) => self.report(Field::Undo, error.message().to_owned(), cx),
        }
    }

    pub fn report(
        &mut self,
        field: Field,
        problem: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.stop_recording(cx);
        self.problem = Some((field, problem.into()));
        cx.notify();
    }

    /// `field` の行に出す、書けなかった理由。
    pub fn problem(&self, field: Field) -> Option<SharedString> {
        let (at, problem) = self.problem.as_ref()?;
        (*at == field).then(|| problem.clone())
    }

    /// `field` の理由を、欄のほうに移すために取り出す。
    pub fn take_problem(&mut self, field: Field) -> Option<SharedString> {
        self.problem
            .take_if(|(at, _)| *at == field)
            .map(|(_, problem)| problem)
    }

    /// 欄で Esc を押した。書きかけの文字を捨てて、設定の値に戻す。
    fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.boards.name.restore(window, cx);
        self.finish_renaming(window, cx);
        self.boards.button.restore(window, cx);
        self.themes.restore(window, cx);
        self.calendars.restore(window, cx);
        self.picker.restore(window, cx);
        self.boards.tints.picker().restore(window, cx);
        cx.notify();
    }

    /// ウィンドウを閉じてよいか。書きかけの文字を書けなければ、1回目は閉じずに、理由を見せる。
    pub fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // 設定ファイルに誤りがあれば、直すまで何も書けない。
        if self.commit(window, cx) || self.error.is_some() {
            return true;
        }
        // 欄を離れると、断った文字は書こうとしないので、次は閉じられる。
        self.focus.focus(window, cx);
        false
    }

    pub fn set_autostart(&mut self, is_on: bool, cx: &mut Context<Self>) {
        self.problem = None;
        if let Err(error) = autostart::set(is_on) {
            let problem = text::view::autostart_failed(&error);
            self.report(Field::Autostart, problem, cx);
        }
        self.autostart = autostart::is_enabled();
        cx.notify();
    }

    pub fn is_recording(&self, field: Field) -> bool {
        self.recording
            .as_ref()
            .is_some_and(|recording| recording.field == field)
    }

    /// ボタンが送るキーを待っている間に、押されたキー。待っていなければ `None`。
    pub fn typed(&self) -> Option<&[KeyChord]> {
        let recording = self.recording.as_ref();
        let recording = recording.filter(|recording| recording.field == Field::Keys);
        recording.map(|recording| recording.typed.as_slice())
    }

    /// 押すと、次に押されたキーを `field` に書くボタン。`label` は、待っていないときの文字。
    pub fn record_button(
        &self,
        field: Field,
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Button {
        let is_recording = self.is_recording(field);
        let label: SharedString = match is_recording {
            true => text::view::press_keys().into(),
            false => label.into(),
        };
        let name = match field {
            Field::Hotkey => text::view::dashboard_keys(&label),
            _ => text::view::sent_keys(&label),
        };
        let face =
            parts::face("record", label).when(is_recording, |face| parts::chosen("record", face));
        parts::pressable("record", name, face, window, cx)
            .on_click(cx.listener(move |settings, _, _, cx| settings.start_recording(field, cx)))
    }

    /// ホットキーなら、次に押されたキーを書く。送るキーなら、待つのをやめたときに、まとめて書く。
    fn start_recording(&mut self, field: Field, cx: &mut Context<Self>) {
        let pressed = super::send(self.events.clone(), Event::Pressed);
        match KeyRecorder::start(pressed) {
            Ok(recorder) => {
                self.problem = None;
                self.recording = Some(Recording {
                    field,
                    typed: Vec::new(),
                    _recorder: recorder,
                });
                cx.notify();
            }
            Err(error) => {
                let problem = text::view::keys_failed(&error);
                self.report(field, problem, cx);
            }
        }
    }

    /// キーを待つのをやめて、押されたキーを捨てる。
    pub fn stop_recording(&mut self, cx: &mut Context<Self>) {
        if self.recording.take().is_some() {
            cx.notify();
        }
    }

    /// キーを待つのをやめて、送るキーを設定に書く。書けなければ、理由を出して `false`。
    pub fn finish_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(recording) = self.recording.take() else {
            return true;
        };
        cx.notify();
        // 1つも押さなければ、前のキーのままにする。
        recording.typed.is_empty() || self.set_keys(recording.typed, window, cx)
    }

    fn record(&mut self, pressed: Pressed, window: &mut Window, cx: &mut Context<Self>) {
        // 押したままのキーは、決めたあとにも届く。
        let Some(recording) = &mut self.recording else {
            return;
        };
        let field = recording.field;
        let chord = match pressed {
            Pressed::Chord(chord) => chord,
            // Esc も、送るキーにできる。
            Pressed::Escape if field == Field::Keys => button::plain(Key::Esc),
            Pressed::Escape => return self.stop_recording(cx),
            Pressed::Unnamed => {
                let problem = text::view::key_unusable();
                self.problem = Some((field, problem.into()));
                return cx.notify();
            }
        };
        if field == Field::Keys {
            recording.typed.push(chord);
            self.problem = None;
            cx.notify();
        } else {
            self.set_hotkey(Some(chord), window, cx);
        }
    }

    pub fn set_hotkey(
        &mut self,
        chord: Option<KeyChord>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_recording(cx);
        self.change(Field::Hotkey, Change::Hotkey(chord), window, cx);
    }

    /// 設定ファイルの場所。
    pub fn path(&self) -> &Path {
        self.editor.path()
    }

    /// 設定ファイルをエディターで開く。なければ、先に例を書き出す。
    pub fn open_file(&mut self, cx: &mut Context<Self>) {
        let path = self.path().to_owned();
        let open = move || {
            config::create_if_missing(&path)?;
            launch::open_text(&path)?;
            Ok(())
        };
        self.open(Field::File, text::view::open_failed(), open, cx);
    }

    /// ほかのアプリで何かを開く `open` を、画面を止めずに動かす。
    ///
    /// 開けなければ、`field` の行に、`failed` と理由を出す。
    pub fn open(
        &mut self,
        field: Field,
        failed: &'static str,
        open: impl FnOnce() -> gpui::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let opening = cx.background_spawn(async move { open() });
        cx.spawn(async move |settings, cx| {
            let opened = opening.await;
            // 失敗するのは、画面を閉じたときだけ。
            let _ = settings.update(cx, |settings, cx| match opened {
                Ok(()) if settings.problem(field).is_some() => {
                    settings.problem = None;
                    cx.notify();
                }
                Ok(()) => {}
                Err(error) => settings.report(field, format!("{failed}: {error:#}"), cx),
            });
        })
        .detach();
    }

    /// `page` へ移る。書きかけの文字を書けなければ、移らずに理由を見せる。
    pub fn open_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if !self.commit(window, cx) {
            return;
        }
        if self.page != page {
            self.scroll = ScrollHandle::new();
            // 前のページでの理由。
            self.problem = None;
            // 中身は、ページの全体と一緒に動く。
            self.boards.turned = Turned::default();
        }
        self.page = page;
        match page {
            Page::Events => self.check_unread_calendars(cx),
            Page::Look => {
                self.open_themes(window, cx);
                self.find_fonts(window, cx);
            }
            Page::About => self.check_update(window, cx),
            _ => {}
        }
        self.follow_choice(window, cx);
    }

    /// ドックのタイルから求められたページへ移る。
    pub fn turn_to_source(&mut self, source: Source, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_recording(window, cx);
        self.boards.chooser = None;
        let tile = match source {
            Source::Pictures => source::first_without_picture(&self.config),
            Source::Calendars | Source::Plugins | Source::Update => None,
        };
        match tile {
            Some((board, page, tile)) => {
                self.open_page(Page::Board(board), window, cx);
                self.look_at_tile(board, page, tile, window, cx);
            }
            None => self.open_page(Page::of(source), window, cx),
        }
        if source == Source::Update {
            self.update_now(window, cx);
        }
    }

    /// 続きを `page` でする、案内の行。
    pub fn guide(
        &self,
        label: impl Into<SharedString>,
        note: impl Into<SharedString>,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let label = label.into();
        let id = format!("guide-{label}");
        let text = text::view::go_to(page.label());
        let face = parts::face(id.clone(), text.clone());
        let go = parts::pressable(id, text, face, window, cx).on_click(
            cx.listener(move |settings, _, window, cx| settings.open_page(page, window, cx)),
        );
        parts::row(label, Some(note.into()), None, go)
    }

    /// 左の一覧と、選んだページ。
    fn pages(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let contents = match self.page {
            Page::General => self.general(window, cx),
            Page::Look => self.look(window, cx),
            Page::Board(board) => div().child(self.board_page(board, window, cx)),
            Page::Events => self.calendars_page(window, cx),
            Page::Plugins => self.plugins_page(window, cx),
            Page::About => self.about(window, cx),
        };
        let head = (self.page == Page::Look).then(|| {
            let head = self.look_head(window, cx);
            div().child(parts::enter("head", head, parts::RISE))
        });
        // 低いウィンドウで残すと、下の設定が少ししか見えない。
        let stays = window.viewport_size().height >= px(640.);
        let (above, within) = match stays {
            true => (head, None),
            false => (None, head),
        };
        let id = self.page.id();
        let contents = parts::enter(id, div().child(contents), parts::RISE);
        let contents = div()
            .flex_none()
            .min_h_full()
            .px(style::MARGIN)
            .pt(if above.is_some() { px(4.) } else { px(20.) })
            .pb(px(20.))
            .children(within.map(|head| head.mb(px(16.))))
            .child(match self.page {
                Page::Board(_) => contents,
                _ => contents.map_element(|contents| contents.max_w(style::COLUMN)),
            });
        let area = div()
            .id(self.page.id())
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&self.scroll)
            .child(contents);
        let area = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(area)
            .vertical_scrollbar(&self.scroll);
        let above = above.map(|head| {
            let head = head.flex_none().px(style::MARGIN).pt(px(20.)).pb(px(12.));
            head.border_b_1().border_color(style::LINE)
        });
        let page = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .children(above)
            .child(area);
        div()
            .size_full()
            .flex()
            .child(self.side(window, cx))
            .child(page)
    }

    fn side(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut item = |id: &'static str, name: &'static str, cx: &mut Context<Self>| {
            let (handle, _) = parts::focus(id.into(), window, cx);
            let item = Button::new(id)
                .track_focus(&handle)
                .accessibility_label(name);
            parts::reachable(item, &handle, window, cx)
                .flex_none()
                .justify_start()
                .h(TOUCHABLE)
                .px(px(12.))
                .rounded(style::RADIUS)
                .text_color(style::MUTED)
                .hover(|item| item.bg(style::SIDE_HOVER))
                // 枠の太さだけ余白を詰めて、文字を動かさない。
                .focus_visible(|item| {
                    item.border_2()
                        .border_color(style::ACCENT)
                        .px(px(12.) - px(2.))
                })
        };
        let pages = Page::ALL.into_iter().enumerate().map(|(at, page)| {
            let label = page.label();
            let is_shown = self.page == page;
            item(label, label, cx)
                .child(label)
                .role(Role::Tab)
                .aria_position_in_set(at)
                .aria_selected(is_shown)
                .when(is_shown, |item| {
                    item.bg(style::CARD)
                        .text_color(style::TEXT)
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                })
                .on_click(cx.listener(move |settings, _, window, cx| {
                    settings.open_page(page, window, cx);
                }))
        });
        let pages = div()
            .id("pages")
            .role(Role::TabList)
            .aria_label(text::view::pages())
            .aria_orientation(Orientation::Vertical)
            .aria_size_of_set(Page::ALL.len())
            .flex()
            .flex_col()
            .flex_none()
            .children(pages.collect::<Vec<_>>());
        let mut step = |id: &'static str, name: &'static str, arrow: &'static str, can: bool| {
            item(id, name, cx)
                // 画面の字体の矢印は、小さくて低い。
                .child(div().mr(px(4.)).font_family("Cambria").child(arrow))
                .child(name)
                .disabled(!can)
                .when(!can, |item| item.opacity(style::DISABLED))
        };
        let undo = step("undo", text::view::undo(), "↶", self.editor.can_undo());
        let redo = step("redo", text::view::redo(), "↷", self.editor.can_redo());
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(style::SIDE_WIDTH)
            .h_full()
            .px(px(8.))
            .py(px(8.))
            .bg(style::SIDE)
            .child(pages)
            .child(div().flex_1())
            .children(self.problem(Field::Undo).map(parts::problem))
            .child(undo.on_click(cx.listener(|settings, _, window, cx| settings.undo(window, cx))))
            .child(redo.on_click(cx.listener(|settings, _, window, cx| settings.redo(window, cx))))
    }

    /// 設定ファイルの誤りだけの画面。
    fn error_screen(
        &self,
        error: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let can_recover = self.editor.can_recover();
        let note = match can_recover {
            true => text::view::fix_or_restore(),
            false => text::view::fix(),
        };
        let open = parts::face("open-broken", text::view::open_config());
        let open = parts::pressable("open-broken", text::view::open_config(), open, window, cx)
            .on_click(cx.listener(|settings, _, _, cx| settings.open_file(cx)));
        let recover = can_recover.then(|| {
            let recover = parts::face("recover", text::view::restore());
            parts::pressable("recover", text::view::restore(), recover, window, cx)
                .on_click(cx.listener(|settings, _, window, cx| settings.recover(window, cx)))
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(16.))
            .p(px(40.))
            .child(
                div()
                    .max_w(px(640.))
                    .text_size(px(15.))
                    .text_center()
                    .child(parts::told("error", error)),
            )
            .child(
                div()
                    .max_w(px(640.))
                    .text_size(style::TEXT_SIZE)
                    .text_center()
                    .text_color(style::MUTED)
                    .child(parts::spoken(note)),
            )
            .child(div().flex().gap(px(8.)).child(open).children(recover))
            .children(self.problem(Field::File).map(parts::problem))
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_scroll(cx);
        let contents: AnyElement = match self.error.clone() {
            Some(error) => self.error_screen(error, window, cx).into_any_element(),
            None => self.pages(window, cx).into_any_element(),
        };
        // 名前のない所にフォーカスがあると、画面の読み上げは、画面の全部を読む。
        let name = match self.error {
            Some(_) => text::app::settings_title(),
            None => self.page.label(),
        };
        parts::screen()
            .id("settings")
            .role(Role::Pane)
            .aria_label(name)
            .track_focus(&self.focus)
            .on_action(cx.listener(|settings, _: &Undo, window, cx| settings.undo(window, cx)))
            .on_action(cx.listener(|settings, _: &Redo, window, cx| settings.redo(window, cx)))
            .on_action(cx.listener(|settings, _: &Escape, window, cx| settings.restore(window, cx)))
            // 文字の欄にいるときは、欄が先に受け取る。
            .on_action(cx.listener(|settings, _: &Paste, window, cx| {
                if settings.page == Page::Events {
                    settings.paste_calendar(None, window, cx);
                }
            }))
            // キーを待つのをやめて、ほかの操作を始めた。
            .capture_any_mouse_down(cx.listener(|settings, _, window, cx| {
                settings.finish_recording(window, cx);
            }))
            .child(contents)
            .children(self.chooser_layer())
    }
}
