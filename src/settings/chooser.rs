//! 画面に重ねて出す、タイルの中身の一覧、アプリの一覧、絵の一覧。

use std::{
    iter,
    ops::Range,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Point, Render,
    Role, ScrollHandle, ScrollStrategy, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Subscription, UniformListScrollHandle, Window, div, font, img, point,
    prelude::FluentBuilder as _, px, rgba, uniform_list,
};
use gpui_kit::{
    base::{Dialog, DialogChangeReason},
    component::{
        input::{Escape, InputEvent, InputState, MoveDown, MoveLeft, MoveRight, MoveUp},
        scroll::ScrollableElement as _,
    },
};

use super::{
    board::Spot,
    parts,
    style::{self, TOUCHABLE},
    symbols::{self, Symbol},
    view::Settings,
};
use crate::{
    config::{self, Action, Icon, Kind},
    platform::{
        apps::{self, App as InstalledApp},
        text::fold,
    },
    text,
    ui::{
        icons::{HasIcons, IconImage, Icons, snap},
        tile::glyph,
    },
    widgets::items::{self, about},
};

const WIDTH: Pixels = px(620.);
const MAX_HEIGHT: Pixels = px(600.);
/// 一覧の上下に残す、後ろの画面の高さ。
const AROUND: Pixels = px(56.);
const PADDING: Pixels = px(12.);
/// 続けて2回押したとみなす、いちばん長い間。Windows の既定の値。
const DOUBLE: Duration = Duration::from_millis(500);
/// アプリの1行の高さ。
const ROW: Pixels = px(44.);
/// アプリのアイコンと、絵の大きさ。
const PICTURE: Pixels = px(24.);
/// タイルの種類の一覧の、1行の数。
const KINDS: usize = 5;
const KIND: Pixels = px(60.);
/// 絵の一覧の、1行の数。
const COLUMNS: usize = 6;
const CELL: Pixels = px(68.);

/// 一覧から選んだものの使い道。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// ここにタイルを足す。
    Add(Spot),
    /// 選んだタイルの中身にする。
    Swap,
    /// 選んだボタンの、開くものにする。
    Target,
    /// 選んだボタンの、アイコンにする。
    Icon,
}

/// 一覧を出している間の状態。破棄すると、読んだアイコンも消える。
pub struct Opened {
    chooser: Entity<Chooser>,
    pub purpose: Purpose,
    /// 閉じたあとに、キーを受け取るもの。
    before: Option<FocusHandle>,
    _subscription: Subscription,
}

impl Opened {
    /// 一覧の、スクロールの位置。
    pub fn scroll(&self, cx: &App) -> ScrollHandle {
        match &self.chooser.read(cx).list {
            List::Apps { scroll, .. } => scroll.0.borrow().base_handle.clone(),
            List::Symbols { scroll, .. } => scroll.clone(),
        }
    }
}

impl Settings {
    pub fn open_chooser(&mut self, purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) {
        if !self.commit(window, cx) {
            return;
        }
        let before = window.focused(cx);
        let chooser = cx.new(|cx| Chooser::new(purpose, window, cx));
        let subscription = cx.subscribe_in(&chooser, window, |settings, _, closed, window, cx| {
            settings.close_chooser(closed, window, cx);
        });
        self.problem = None;
        self.boards.chooser = Some(Opened {
            chooser,
            purpose,
            before,
            _subscription: subscription,
        });
        cx.notify();
    }

    fn close_chooser(&mut self, closed: &Closed, window: &mut Window, cx: &mut Context<Self>) {
        let Some(opened) = self.boards.chooser.take() else {
            return;
        };
        cx.notify();
        if let Some(before) = opened.before {
            before.focus(window, cx);
        }
        let (kind, label, action) = match closed {
            Closed::Empty => return,
            Closed::Kind(kind) => (*kind, about(*kind).name, None),
            Closed::App(app) if opened.purpose == Purpose::Target => {
                return self.set_target(app.target.clone(), &app.name, window, cx);
            }
            Closed::App(app) => {
                let path = app.target.clone();
                let args = Vec::new();
                let action = Action::Launch { path, args };
                (Kind::Button, app.name.as_str(), Some(action))
            }
            Closed::Symbol(glyph) => {
                return self.set_icon(&Icon::Glyph(*glyph), window, cx);
            }
        };
        match opened.purpose {
            Purpose::Add(spot) => self.add(spot, kind, label, action.as_ref(), window, cx),
            Purpose::Swap => self.swap(kind, label, action.as_ref(), window, cx),
            Purpose::Target | Purpose::Icon => {}
        }
    }

    /// 出している一覧。後ろの画面には、マウスも指も届かない。
    pub fn chooser_layer(&self) -> Option<Div> {
        let opened = self.boards.chooser.as_ref()?;
        let layer = div().absolute().inset_0().occlude();
        Some(layer.child(opened.chooser.clone()))
    }
}

/// 一覧を閉じた知らせ。選んだものがあれば、それも伝える。
enum Closed {
    Empty,
    Kind(Kind),
    App(InstalledApp),
    Symbol(char),
}

enum Apps {
    Reading,
    Failed(SharedString),
    /// アプリと、`fold` を通した名前。
    Read(Vec<(InstalledApp, String)>),
}

enum List {
    Apps {
        /// 上に並べる、タイルの種類。アプリだけを選ぶときは `None`。
        kinds: Option<Vec<Kind>>,
        all: Apps,
        /// 見つかったものの、`all` の中の番号。
        found: Vec<usize>,
        scroll: UniformListScrollHandle,
    },
    Symbols {
        lines: Vec<Line>,
        scroll: ScrollHandle,
    },
}

/// 絵の一覧の1行。
#[derive(Debug, Clone, PartialEq)]
enum Line {
    Heading(&'static str),
    Symbols(Vec<Symbol>),
}

pub struct Chooser {
    input: Entity<InputState>,
    list: List,
    /// Enter で選ばれるもの。見つかったものを、上から数えた番号。
    at: usize,
    icons: Icons,
    focus: FocusHandle,
    opened: Instant,
    _subscription: Subscription,
}

impl EventEmitter<Closed> for Chooser {}

impl HasIcons for Chooser {
    fn icons(&mut self) -> &mut Icons {
        &mut self.icons
    }
}

impl Chooser {
    fn new(purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = match purpose {
            Purpose::Icon => text::chooser::find_icon(),
            Purpose::Target => text::chooser::find_app(),
            Purpose::Add(_) | Purpose::Swap => text::chooser::find_any(),
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        input.update(cx, |input, cx| input.focus(window, cx));
        let subscription =
            cx.subscribe_in(&input, window, |chooser, _, event, _, cx| match event {
                InputEvent::Change => chooser.search(cx),
                InputEvent::PressEnter { .. } => chooser.choose(chooser.at, cx),
                _ => {}
            });
        let list = match purpose {
            Purpose::Icon => List::Symbols {
                lines: symbol_lines("", |_| false),
                scroll: ScrollHandle::new(),
            },
            Purpose::Add(_) | Purpose::Swap | Purpose::Target => {
                Self::read_apps(cx);
                List::Apps {
                    kinds: (purpose != Purpose::Target).then(|| items::ADDABLE.into()),
                    all: Apps::Reading,
                    found: Vec::new(),
                    scroll: UniformListScrollHandle::new(),
                }
            }
        };
        Self {
            input,
            list,
            at: 0,
            icons: Icons::default(),
            focus: cx.focus_handle(),
            opened: Instant::now(),
            _subscription: subscription,
        }
    }

    fn read_apps(cx: &mut Context<Self>) {
        let reading = cx.background_spawn(async {
            let named = |app: InstalledApp| {
                let name = fold(&app.name);
                (app, name)
            };
            apps::list().map(|apps| apps.into_iter().map(named).collect())
        });
        cx.spawn(async move |chooser, cx| {
            let read = reading.await;
            // 失敗するのは、読み終える前に閉じたときだけ。
            let _ = chooser.update(cx, |chooser, cx| {
                if let List::Apps { all, .. } = &mut chooser.list {
                    *all = match read {
                        Ok(apps) => Apps::Read(apps),
                        Err(error) => Apps::Failed(text::chooser::apps_unreadable(&error).into()),
                    };
                }
                chooser.search(cx);
            });
        })
        .detach();
    }

    fn has_query(&self, cx: &Context<Self>) -> bool {
        !self.input.read(cx).value().is_empty()
    }

    /// 欄に書いてある言葉で、絞り込む。
    fn search(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value();
        match &mut self.list {
            List::Apps {
                kinds,
                all,
                found,
                scroll,
            } => {
                let apps = match all {
                    Apps::Read(apps) => &apps[..],
                    Apps::Reading | Apps::Failed(_) => &[],
                };
                let words = words(&query);
                if let Some(kinds) = kinds {
                    *kinds = items::ADDABLE.into();
                    kinds.retain(|&kind| has_words(&fold(&kind_words(kind)), &words));
                }
                *found = (0..apps.len())
                    .filter(|&index| has_words(&apps[index].1, &words))
                    .collect();
                scroll.scroll_to_item(0, ScrollStrategy::Top);
            }
            List::Symbols { lines, scroll } => {
                *lines = symbol_lines(&query, |symbol| is_drawn(symbol, cx));
                scroll.set_offset(point(px(0.), px(0.)));
            }
        }
        self.at = 0;
        cx.notify();
    }

    /// 1行ごとの、選べるものの数。
    fn counts(&self) -> Vec<usize> {
        match &self.list {
            List::Apps { kinds, found, .. } => {
                let kinds = kinds.iter().flat_map(|kinds| kinds.chunks(KINDS));
                kinds
                    .map(<[_]>::len)
                    .chain(iter::repeat_n(1, found.len()))
                    .collect()
            }
            List::Symbols { lines, .. } => lines
                .iter()
                .map(|line| match line {
                    Line::Heading(_) => 0,
                    Line::Symbols(symbols) => symbols.len(),
                })
                .collect(),
        }
    }

    fn step(&mut self, step: Step, cx: &mut Context<Self>) {
        let counts = self.counts();
        self.at = stepped(&counts, self.at, step);
        if let Some((line, _)) = line_of(&counts, self.at) {
            match &self.list {
                List::Apps { kinds, scroll, .. } => {
                    let above = kinds
                        .as_ref()
                        .map_or(0, |kinds| kinds.len().div_ceil(KINDS));
                    if let Some(line) = line.checked_sub(above) {
                        scroll.scroll_to_item(line, ScrollStrategy::Nearest);
                    }
                }
                List::Symbols { scroll, .. } => scroll.scroll_to_item(line),
            }
        }
        cx.notify();
    }

    /// 見つかったものの、`at` 番目を選んで閉じる。
    fn choose(&self, at: usize, cx: &mut Context<Self>) {
        let chosen = match &self.list {
            List::Apps {
                kinds, all, found, ..
            } => {
                let kinds = kinds.as_deref().unwrap_or_default();
                match (at.checked_sub(kinds.len()), all) {
                    (None, _) => Some(Closed::Kind(kinds[at])),
                    (Some(at), Apps::Read(apps)) => found
                        .get(at)
                        .map(|&index| Closed::App(apps[index].0.clone())),
                    (Some(_), Apps::Reading | Apps::Failed(_)) => None,
                }
            }
            List::Symbols { lines, .. } => {
                let mut symbols = lines.iter().flat_map(|line| match line {
                    Line::Heading(_) => &[][..],
                    Line::Symbols(symbols) => symbols,
                });
                symbols.nth(at).map(|symbol| Closed::Symbol(symbol.glyph))
            }
        };
        if let Some(chosen) = chosen {
            cx.emit(chosen);
        }
    }
}

/// 選んでいるものの動き。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Previous,
    Next,
    Up,
    Down,
}

/// `at` 番目のものがある行と、その中の番号。`counts` は、1行ごとの数。
fn line_of(counts: &[usize], at: usize) -> Option<(usize, usize)> {
    let mut start = 0;
    counts.iter().enumerate().find_map(|(line, count)| {
        let column = at.checked_sub(start)?;
        start += count;
        (column < *count).then_some((line, column))
    })
}

/// `at` 番目から `step` だけ動いた番号。端では動かない。
fn stepped(counts: &[usize], at: usize, step: Step) -> usize {
    let Some((line, column)) = line_of(counts, at) else {
        return 0;
    };
    let first = |line: usize| counts[..line].iter().sum::<usize>();
    let is_filled = |&line: &usize| counts[line] > 0;
    let line = match step {
        Step::Previous => return at.saturating_sub(1),
        Step::Next => return (at + 1).min(first(counts.len()) - 1),
        Step::Up => (0..line).rev().find(is_filled),
        Step::Down => (line + 1..counts.len()).find(is_filled),
    };
    line.map_or(at, |line| first(line) + column.min(counts[line] - 1))
}

/// 種類を探すときに見る、名前と、ほかの言葉。
fn kind_words(kind: Kind) -> String {
    let words = match kind {
        Kind::Button => text::chooser::words_button(),
        Kind::Media => text::chooser::words_media(),
        Kind::Volume => text::chooser::words_volume(),
        Kind::Microphone => text::chooser::words_microphone(),
        Kind::Brightness => text::chooser::words_brightness(),
        Kind::Clock => text::chooser::words_clock(),
        Kind::Timer => text::chooser::words_timer(),
        Kind::Calendar => text::chooser::words_calendar(),
        Kind::Events => text::chooser::words_events(),
        Kind::System => text::chooser::words_system(),
        Kind::Agents => "claude codex",
        Kind::Usage => text::chooser::words_usage(),
        Kind::Picture => text::chooser::words_picture(),
    };
    format!("{} {words}", about(kind).name)
}

fn words(query: &str) -> Vec<String> {
    query.split_whitespace().map(fold).collect()
}

/// `text` は、`fold` を通したもの。
fn has_words(text: &str, words: &[String]) -> bool {
    words.iter().all(|word| text.contains(word))
}

/// `query` で見つかる絵。種類ごとに、見出しの下に並べる。
///
/// 絵の番号なら、それを一番上に出す。一覧にない番号は、`is_drawn` のものだけを出す。
fn symbol_lines(query: &str, is_drawn: impl Fn(char) -> bool) -> Vec<Line> {
    let words = words(query);
    let mut lines = Vec::new();
    let mut add = |heading, symbols: &[Symbol]| {
        if !symbols.is_empty() {
            let symbols = symbols.chunks(COLUMNS).map(<[_]>::to_vec);
            lines.extend(iter::once(Line::Heading(heading)).chain(symbols.map(Line::Symbols)));
        }
    };
    if let Some(glyph) = config::glyph(&half_width(query.trim())) {
        let mut listed = symbols::groups().flat_map(|(_, symbols)| symbols);
        let listed = listed.find(|symbol| symbol.glyph == glyph);
        let found = listed.or_else(|| {
            is_drawn(glyph).then_some(Symbol {
                glyph,
                name: text::chooser::icon_by_number(),
                words: "",
            })
        });
        add(text::chooser::number(), found.as_slice());
    }
    for (heading, symbols) in symbols::groups() {
        let is_found = |symbol: &Symbol| {
            let text = [symbol.name, symbol.words].join(" ");
            words.is_empty() || has_words(&fold(&text), &words)
        };
        let found: Vec<_> = symbols.into_iter().filter(is_found).collect();
        add(heading, &found);
    }
    lines
}

/// 全角の英数字を、半角にする。
fn half_width(text: &str) -> String {
    let half = |c| match c {
        '！'..='～' => char::from_u32(u32::from(c) - 0xfee0).unwrap_or(c),
        _ => c,
    };
    text.chars().map(half).collect()
}

/// Segoe Fluent Icons に、空でない絵があるか。
fn is_drawn(symbol: char, cx: &App) -> bool {
    let fonts = cx.text_system();
    let font = fonts.resolve_font(&font("Segoe Fluent Icons"));
    let bounds = fonts.typographic_bounds(font, PICTURE, symbol);
    bounds.is_ok_and(|bounds| !bounds.is_empty())
}

/// 描画。
impl Chooser {
    /// Enter で選ばれるものの名前。
    fn chosen_name(&self) -> Option<SharedString> {
        match &self.list {
            List::Apps {
                kinds, all, found, ..
            } => {
                let kinds = kinds.as_deref().unwrap_or_default();
                if let Some(&kind) = kinds.get(self.at) {
                    return Some(about(kind).name.into());
                }
                let Apps::Read(apps) = all else { return None };
                let app = found.get(self.at - kinds.len())?;
                Some(SharedString::from(&apps[*app].0.name))
            }
            List::Symbols { lines, .. } => {
                let mut symbols = lines.iter().flat_map(|line| match line {
                    Line::Heading(_) => &[][..],
                    Line::Symbols(symbols) => symbols,
                });
                Some(symbols.nth(self.at)?.name.into())
            }
        }
    }

    /// 押すか、キーで選べるもの。
    fn option(&self, at: usize, name: SharedString, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id(("option", at))
            .role(Role::ListBoxOption)
            .aria_label(name)
            .aria_selected(at == self.at)
            .aria_position_in_set(at)
            .flex()
            .items_center()
            .rounded(style::RADIUS)
            .hover(|option| option.bg(style::FIELD))
            .when(at == self.at, |option| option.bg(style::FAINT))
            .on_click(cx.listener(move |chooser, event: &ClickEvent, _, cx| {
                // 一覧を出した所での、続けての2回目で、下に来たものを選ばない。
                if event.click_count() < 2 {
                    chooser.choose(at, cx);
                }
            }))
    }

    /// 見つかったアプリの、`row` 番目の行。`at` は、選ぶための番号。
    fn app_row(
        &mut self,
        row: usize,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let List::Apps {
            all: Apps::Read(apps),
            found,
            ..
        } = &self.list
        else {
            return None;
        };
        let app = &apps[*found.get(row)?].0;
        let name = SharedString::from(&app.name);
        let (pixels, side) = snap(PICTURE, window.scale_factor());
        let picture = match self.icons.get(&app.target, pixels, cx) {
            IconImage::Ready { image, .. } => Some(img(image.clone()).size_full()),
            IconImage::Loading { .. } | IconImage::Unavailable => None,
        };
        let row = self
            .option(at, name.clone(), cx)
            .w_full()
            .h(ROW)
            .px(px(12.))
            .gap(px(12.))
            .child(div().flex_none().size(side).children(picture))
            .child(div().flex_1().min_w_0().truncate().child(name));
        Some(row)
    }

    /// タイルの種類を、何行かに並べたもの。
    fn kinds(&self, kinds: &[Kind], cx: &mut Context<Self>) -> Div {
        let mut lines = Vec::new();
        for (line, kinds) in kinds.chunks(KINDS).enumerate() {
            let mut cells = Vec::with_capacity(KINDS);
            for (column, &kind) in kinds.iter().enumerate() {
                let about = about(kind);
                let cell = self
                    .option(line * KINDS + column, about.name.into(), cx)
                    .flex_col()
                    .justify_center()
                    .gap(px(4.))
                    .w((WIDTH - PADDING * 2.) / KINDS as f32)
                    .h(KIND)
                    .child(glyph(about.symbol, PICTURE))
                    .child(about.name);
                cells.push(cell);
            }
            lines.push(div().flex().children(cells));
        }
        div().flex_none().children(lines)
    }

    /// `first` は、行の最初のものの番号。
    fn symbol_line(&self, first: usize, line: &Line, cx: &mut Context<Self>) -> Div {
        match line {
            Line::Heading(heading) => {
                let heading = parts::heading(heading).mt(px(8.)).px(px(6.));
                div().flex_none().child(heading)
            }
            Line::Symbols(symbols) => {
                let cells: Vec<_> = symbols
                    .iter()
                    .enumerate()
                    .map(|(index, symbol)| {
                        self.option(first + index, symbol.name.into(), cx)
                            .flex_col()
                            .justify_center()
                            .gap(px(6.))
                            .w((WIDTH - PADDING * 2.) / COLUMNS as f32)
                            .h(CELL)
                            .child(glyph(symbol.glyph, PICTURE))
                            .child(
                                div()
                                    .w_full()
                                    .text_size(style::SMALL)
                                    .text_color(style::MUTED)
                                    .text_center()
                                    .truncate()
                                    .child(symbol.name),
                            )
                    })
                    .collect();
                div().flex().flex_none().children(cells)
            }
        }
    }

    /// タイルの種類があれば、上に残して、下のアプリだけをスクロールする。
    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let kinds = match &self.list {
            List::Apps {
                kinds: Some(kinds), ..
            } if !kinds.is_empty() => kinds,
            _ => return self.rows(cx),
        };
        let heading = |text| parts::heading(text).flex_none().mt(px(4.)).px(px(6.));
        let has_rows = !matches!(
            &self.list,
            List::Apps { all: Apps::Read(_), found, .. } if found.is_empty()
        );
        let apps = has_rows.then(|| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(heading(text::chooser::app_button()).mt(px(12.)))
                .child(div().flex_1().min_h_0().child(self.rows(cx)))
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(heading(text::chooser::content()))
            .child(self.kinds(kinds, cx))
            .children(apps)
            .into_any_element()
    }

    fn rows(&self, cx: &mut Context<Self>) -> AnyElement {
        let message = |text: SharedString| {
            let message = div().size_full().p(px(16.)).text_center();
            let message = message
                .text_size(style::SMALL)
                .text_color(style::MUTED)
                .child(parts::told("message", text));
            message.into_any_element()
        };
        match &self.list {
            List::Apps {
                all: Apps::Reading, ..
            } => message(text::chooser::loading().into()),
            List::Apps {
                all: Apps::Failed(problem),
                ..
            } => message(problem.clone()),
            _ if self.counts().is_empty() => message(text::chooser::not_found().into()),
            List::Apps {
                kinds,
                found,
                scroll,
                ..
            } => {
                let above = kinds.as_ref().map_or(0, Vec::len);
                let rows = cx.processor(move |chooser, range: Range<usize>, window, cx| {
                    range
                        .filter_map(|row| chooser.app_row(row, above + row, window, cx))
                        .collect::<Vec<_>>()
                });
                let rows = uniform_list("apps", found.len(), rows)
                    .track_scroll(scroll)
                    .size_full();
                div()
                    .relative()
                    .size_full()
                    .child(rows)
                    .vertical_scrollbar(scroll)
                    .into_any_element()
            }
            List::Symbols { lines, scroll } => {
                let mut first = 0;
                let mut rows = Vec::new();
                for (line, count) in lines.iter().zip(self.counts()) {
                    rows.push(self.symbol_line(first, line, cx));
                    first += count;
                }
                let rows = div()
                    .id("symbols")
                    .size_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(scroll)
                    .children(rows);
                div()
                    .relative()
                    .size_full()
                    .child(rows)
                    .vertical_scrollbar(scroll)
                    .into_any_element()
            }
        }
    }
}

impl Render for Chooser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 横にも並ぶ一覧では、← と → でも選ぶ。
        let (label, is_wide) = match &self.list {
            List::Apps { kinds: Some(_), .. } => (text::chooser::choose_content(), true),
            List::Apps { kinds: None, .. } => (text::chooser::find_app(), false),
            List::Symbols { .. } => (text::chooser::find_icon_title(), true),
        };
        let close = div()
            .id("close")
            .role(Role::Button)
            .aria_label(text::chooser::close())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(TOUCHABLE)
            .rounded(style::RADIUS)
            .hover(|close| close.bg(style::FIELD))
            .child(glyph('\u{E711}', px(14.)))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed::Empty)));
        let search = div()
            .flex()
            .flex_none()
            .gap(px(6.))
            .child(parts::text_field(&self.input, label, window, cx).flex_1())
            .child(close);
        let list = div()
            .id("choices")
            .role(Role::ListBox)
            .aria_label(label)
            .aria_size_of_set(self.counts().iter().sum())
            .flex_1()
            .min_h_0()
            // 一覧を押しても、欄からフォーカスを移さない。
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(self.list(cx));
        let popup = div()
            .occlude()
            .flex()
            .flex_col()
            .gap(px(8.))
            .w(WIDTH)
            .h((window.viewport_size().height - AROUND).min(MAX_HEIGHT))
            .p(PADDING)
            .rounded(px(10.))
            .border_1()
            .border_color(style::FAINT)
            .bg(style::CARD)
            .text_color(style::TEXT)
            .font_family(style::font())
            .text_size(style::TEXT_SIZE)
            .shadow_lg()
            // 後ろの画面に渡すと、書きかけの文字を戻す操作になり、一覧が閉じない。
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(Closed::Empty)))
            // 欄に打ちながら、一覧を動かす。
            .capture_action(cx.listener(|chooser, _: &MoveUp, _, cx| {
                cx.stop_propagation();
                chooser.step(Step::Up, cx);
            }))
            .capture_action(cx.listener(|chooser, _: &MoveDown, _, cx| {
                cx.stop_propagation();
                chooser.step(Step::Down, cx);
            }))
            .when(is_wide, |popup| {
                popup
                    // 書いた文字があれば、欄の中を動く。
                    .capture_action(cx.listener(|chooser, _: &MoveLeft, _, cx| {
                        if chooser.has_query(cx) {
                            return;
                        }
                        cx.stop_propagation();
                        chooser.step(Step::Previous, cx);
                    }))
                    .capture_action(cx.listener(|chooser, _: &MoveRight, _, cx| {
                        if chooser.has_query(cx) {
                            return;
                        }
                        cx.stop_propagation();
                        chooser.step(Step::Next, cx);
                    }))
            })
            .child(search)
            .child(list)
            // フォーカスは欄にあるので、選んでいるものは、ここから読ませる。
            .children(self.chosen_name().map(|name| {
                parts::told("chosen", name)
                    .absolute()
                    .size_0()
                    .overflow_hidden()
            }));
        let chooser = cx.entity().downgrade();
        Dialog::new(cx)
            .focus_handle(self.focus.clone())
            .accessibility_label(label)
            .backdrop(parts::enter(
                "backdrop",
                div().size_full().bg(rgba(0x0000_0099)),
                Point::default(),
            ))
            .popup(parts::enter("popup", popup, parts::RISE))
            // Enter は、欄が受け取っている。
            .on_ok(|_, _, _| false)
            .on_open_change(move |_, reason, _, cx| {
                // 失敗するのは、もう閉じたときだけ。
                let _ = chooser.update(cx, |chooser, cx| {
                    // 見本を続けて2回押したときの2回目で、出したばかりの一覧を閉じない。
                    let is_second = reason == DialogChangeReason::BackdropPress
                        && chooser.opened.elapsed() < DOUBLE;
                    if !is_second {
                        cx.emit(Closed::Empty);
                    }
                });
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_found_in_any_width_case_and_order() {
        let found = |name: &str, query: &str| has_words(&fold(name), &words(query));
        for query in ["studio", "ＳＴＵＤＩＯ", "code vis", "　Visual　", ""] {
            assert!(found("Visual Studio Code", query), "{query}");
        }
        assert!(found("メモ帳", "めも"));
        assert!(found("ﾌﾞﾗｳｻﾞ", "ブラウザ"));
        assert!(!found("Visual Studio Code", "codes"));
        assert!(!found("Visual Studio Code", "code note"));
    }

    /// `query` で見つかる絵の名前。
    fn names(query: &str) -> Vec<&'static str> {
        let lines = symbol_lines(query, |glyph| glyph != '\u{E999}');
        let symbols = lines.into_iter().flat_map(|line| match line {
            Line::Heading(_) => Vec::new(),
            Line::Symbols(symbols) => symbols,
        });
        symbols.map(|symbol| symbol.name).collect()
    }

    #[test]
    fn symbols_are_found_by_name_word_and_number() {
        assert_eq!(names("消音"), ["消音", "マイクを消音"]);
        assert!(names("スピーカー").contains(&"音量"));
        assert_eq!(names("e714"), ["ビデオカメラ"]);
        assert_eq!(names(" Ｅ７１４ "), ["ビデオカメラ"]);
        assert_eq!(names("F000"), ["一覧にないアイコン"]);
        assert!(names("E999").is_empty(), "空の絵");
        assert!(names("0041").is_empty(), "絵ではない文字");
        assert!(names("ないもの").is_empty());
    }

    #[test]
    fn every_symbol_is_listed_under_its_heading_without_a_query() {
        let lines = symbol_lines("", |_| false);
        let all = symbols::groups().flat_map(|(_, symbols)| symbols);
        assert_eq!(names("").len(), all.count());
        assert_eq!(lines[0], Line::Heading(text::symbols::sounds()));
        let is_short = |line: &Line| match line {
            Line::Heading(_) => true,
            Line::Symbols(symbols) => (1..=COLUMNS).contains(&symbols.len()),
        };
        assert!(lines.iter().all(is_short));
    }

    #[test]
    fn arrows_skip_the_headings_and_stop_at_the_ends() {
        // 見出し、3つ、1つ、見出し、2つ。
        let counts = [0, 3, 1, 0, 2];
        for (at, step, expected) in [
            (0, Step::Up, 0),
            (0, Step::Previous, 0),
            (2, Step::Next, 3),
            (2, Step::Down, 3),
            (3, Step::Down, 4),
            (3, Step::Up, 0),
            (5, Step::Up, 3),
            (5, Step::Down, 5),
            (5, Step::Next, 5),
        ] {
            assert_eq!(stepped(&counts, at, step), expected, "{at} {step:?}");
        }
        assert_eq!(line_of(&counts, 4), Some((4, 0)));
        assert_eq!(line_of(&counts, 6), None);
        assert_eq!(stepped(&[], 0, Step::Next), 0);
    }
}
