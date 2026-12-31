//! 「ドック」と「ダッシュボード」のページ。見本を引いて、タイルを並べる。

use std::{cell::Cell, mem, rc::Rc, sync::Arc};

use gpui::{
    Anchor, AnyElement, App, Bounds, Context, Div, DragMoveEvent, ExternalPaths, FocusHandle,
    FontWeight, InteractiveElement as _, IntoElement as _, KeyDownEvent, Keystroke, MouseButton,
    ParentElement as _, Pixels, Point, Role, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, deferred, div,
    prelude::FluentBuilder as _, px, size,
};
use gpui_kit::{
    base::{InteractiveElementExt as _, Popover},
    component::{ThemeStyled as _, scroll::ScrollableMask},
};

use super::{
    button::ButtonPanel,
    chooser::{Opened, Purpose},
    drag::{self, Drag, Held},
    dropped::{Aim, Over},
    entry::Entry,
    mini::{Face, Mini},
    parts::{self, pressable, title},
    style,
    tile::Tints,
    view::{Field, Page as Screen, Settings},
};
use crate::{
    advice,
    config::{
        Action, Board, Change, Config, Fields, Grid, Kind, Landing, Line, Page, PageChange,
        PageEdit, Pages, Place, Setting, Tile, TileEdit, Widget,
    },
    platform::system,
    text::{self, Language},
    theme::{self, Theme},
    ui::{
        icons::{HasIcons, Icons},
        material,
        pictures::Pictures,
        tile::glyph,
    },
    widgets::{items::about, part::placed},
};

/// 見本の板の縁。
const BORDER: Pixels = px(1.);
/// 選んだタイルの枠と、タイルの間。
const OUTSET: Pixels = px(3.);
/// ページのタブの間。
const TAB_GAP: Pixels = px(6.);
/// 引いているタブを離す所の線の太さ。
const MARK: Pixels = px(3.);
/// 縦長の見本と、その右に並べる板の間。
const ASIDE: Pixels = px(16.);
/// 横長の見本の高さの上限。ウィンドウの高さに対する割合。
const SHARE: f32 = 0.4;
/// 縦長の見本の上下にある、見出しなどの高さ。
const AROUND: Pixels = px(180.);
/// ページを替えたときに、見本が横から動いてくる長さ。
const SLIDE: Pixels = px(24.);
/// 見本の右の、列を増減する所の幅。
const STRIP: Pixels = px(44.);

/// 見ているページと、選んでいるタイル。番号は、どれも 0 から数える。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Chosen {
    page: usize,
    tile: Option<usize>,
}

impl Chosen {
    /// ページの並びが `old` から `new` に変わっても、同じページとタイルを選び続ける。
    fn follow(self, old: Option<&Pages>, new: Option<&Pages>) -> Self {
        let Some(new) = new else {
            return Self::default();
        };
        let before = old.map(|old| old.get(old.id(self.page)));
        let same = before.and_then(|before| new.iter().position(|page| page.id == before.id));
        // 名前が変わったか、消えた。
        let page = same.unwrap_or(self.page).min(new.last());
        let tiles = &new.get(new.id(page)).tiles;
        let tile = self.tile.zip(before).and_then(|(tile, before)| {
            if same.is_some() && before.tiles.len() == tiles.len() {
                return Some(tile);
            }
            let before = before.tiles.get(tile)?;
            tiles.iter().position(|tile| tile == before)
        });
        Self { page, tile }
    }
}

/// 今のページを開いてから、見ているものを替えた回数。替わったときだけ、中身を動かすため。
#[derive(Debug, Default, Clone, Copy)]
pub struct Turned {
    /// 並びのページ。
    page: usize,
    /// 最後に替えたとき、後ろのページへ移ったか。
    is_forward: bool,
    /// 選んだタイル。
    tile: usize,
}

/// 追加するタイルを置く所。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    /// 空いている所を、上の行から探す。
    Anywhere,
    /// この列と行のマスを含む所。大きさは、種類に合わせる。
    Over([u8; 2]),
    Exact(Place),
}

/// 「ドック」と「ダッシュボード」のページの状態。
pub struct Boards {
    dock: Chosen,
    dashboard: Chosen,
    pub drag: Option<Drag>,
    /// 続けて押したときの、1回目に押したもの。押している間に並びがずれると、別のものが下に来る。
    pub tapped: Option<Held>,
    /// 見本の上に引いてきた、ほかのアプリのファイル。
    pub over: Option<Over>,
    pub turned: Turned,
    /// 「移す」の行き先を出しているか。
    is_sending: bool,
    /// 右クリックのメニューを出している、見本の中の位置。相手は、選んだタイル。
    menu: Option<Point<Pixels>>,
    pub chooser: Option<Opened>,
    /// 並べ直した結果を伝える文。ほかのことをすると、消える。
    pub advice: Option<SharedString>,
    /// ページの名前の欄。
    pub name: Entry,
    /// 名前の欄を、ページの設定ではなく、タブの上に出しているか。
    pub is_renaming: bool,
    pub button: ButtonPanel,
    pub tints: Tints,
    /// この PC に固定されたドライブ。
    pub drives: Vec<char>,
    icons: Icons,
    /// 見本のタイルに敷く画像。
    pub pictures: Pictures,
    /// 引いたタイルを離すと消える所。最後に描いたときのもの。
    trash: Rc<Cell<Bounds<Pixels>>>,
    pub tabs: ScrollHandle,
    /// 見本。タイルを引いたり、足したり、消したりしたあとに、キーを受け取る。
    pub focus: FocusHandle,
}

impl Boards {
    pub fn new(window: &mut Window, cx: &mut Context<Settings>) -> Self {
        Self {
            dock: Chosen::default(),
            dashboard: Chosen::default(),
            drag: None,
            tapped: None,
            over: None,
            turned: Turned::default(),
            is_sending: false,
            menu: None,
            chooser: None,
            advice: None,
            name: Entry::new("", window, cx),
            is_renaming: false,
            button: ButtonPanel::new(window, cx),
            tints: Tints::new(window, cx),
            drives: system::fixed_drives(),
            icons: Icons::default(),
            pictures: Pictures::mirror(),
            trash: Rc::default(),
            tabs: ScrollHandle::new(),
            focus: cx.focus_handle(),
        }
    }

    /// 設定が変わった。引いていたものは、もうないかもしれない。
    pub fn follow(&mut self, old: &Config, new: &Config) {
        self.drag = None;
        self.menu = None;
        // 位置を変えるたびに、前の絵が残らないようにする。
        self.pictures.forget_unused();
        for (chosen, board) in [
            (&mut self.dock, Board::Dock),
            (&mut self.dashboard, Board::Dashboard),
        ] {
            let [old, new] = [old, new].map(|config| config.pages_of(board).map(Arc::as_ref));
            *chosen = chosen.follow(old, new);
        }
    }

    /// 中身を選んでいる間の、足すタイルを置く所。
    fn adding_to(&self) -> Option<Spot> {
        match self.chooser.as_ref()?.purpose {
            Purpose::Add(spot) => Some(spot),
            Purpose::Swap | Purpose::Target | Purpose::Icon => None,
        }
    }

    fn chosen(&mut self, board: Board) -> &mut Chosen {
        match board {
            Board::Dock => &mut self.dock,
            Board::Dashboard => &mut self.dashboard,
        }
    }
}

impl HasIcons for Settings {
    fn icons(&mut self) -> &mut Icons {
        &mut self.boards.icons
    }
}

/// 見ているページ。
pub struct Shown {
    pub board: Board,
    pub pages: Arc<Pages>,
    /// 0 から数えた、ページの番号。
    pub index: usize,
    pub tile: Option<usize>,
}

impl Shown {
    pub fn page(&self) -> &Page {
        self.pages.get(self.pages.id(self.index))
    }
}

/// タイルの場所か大きさの、1マス分の動き。
#[derive(Debug, Clone, Copy)]
pub enum Step {
    Column(i8),
    Row(i8),
    Width(i8),
    Height(i8),
}

impl Step {
    /// 矢印か、Shift と矢印のキーの動き。
    fn from_key(key: &Keystroke) -> Option<Self> {
        let modifiers = key.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform {
            return None;
        }
        let (is_across, by) = match key.key.as_str() {
            "left" => (true, -1),
            "right" => (true, 1),
            "up" => (false, -1),
            "down" => (false, 1),
            _ => return None,
        };
        Some(match (modifiers.shift, is_across) {
            (false, true) => Self::Column(by),
            (false, false) => Self::Row(by),
            (true, true) => Self::Width(by),
            (true, false) => Self::Height(by),
        })
    }

    /// `page` の `tile` 番目のタイルを動かす書き換え。できなければ `None`。
    pub fn edit(self, page: &Page, tile: usize) -> Option<TileEdit> {
        let mut place = page.tiles[tile].place;
        let (side, by) = match self {
            Self::Column(by) => (&mut place.column, by),
            Self::Row(by) => (&mut place.row, by),
            Self::Width(by) => (&mut place.width, by),
            Self::Height(by) => (&mut place.height, by),
        };
        *side = side.checked_add_signed(by)?;
        page.put(tile, place)
    }
}

/// `from` 番目のタブを `x` で離したときの番号。`centers` は、今のタブの真ん中。
fn landing_tab(centers: impl Iterator<Item = Pixels>, from: usize, x: Pixels) -> usize {
    let others = centers.enumerate().filter(|&(index, _)| index != from);
    others.filter(|&(_, center)| center < x).count()
}

/// `pages` にまだない、新しいページの名前。
fn new_name(pages: Option<&Pages>) -> String {
    let used = pages.into_iter().flat_map(Pages::iter);
    advice::new_names(used.map(|page| &*page.id), 1).remove(0)
}

/// `board` のタイル `tile` を、`to` のページの空いている所へ移したときの場所。移せなければ、その理由。
///
/// `pages` と `others` は、今のページの並びと、行き先のページの並び。
fn landing_on(
    (board, pages): (Board, &Pages),
    tile: &Tile,
    (to, others): (Board, &Pages),
    index: usize,
) -> Result<Place, String> {
    if let Widget::Button(button) = &tile.widget
        && let Some(Action::Page(page)) = button.action
        && board != to
    {
        let name = &pages.get(page).id;
        // 同じ名前のページがあっても、別のページ。
        return Err(text::board::page_in_use(name, to_name(to)));
    }
    let page = others.get(others.id(index));
    let Place { width, height, .. } = tile.place;
    let place = page.vacancy(width, height);
    // 縮めて置くと、見た目が変わる。
    place
        .filter(|place| (place.width, place.height) == (width, height))
        .ok_or_else(|| text::board::no_room(&page.id, width, height))
}

/// 足すボタンに書く項目。
pub fn button_fields(label: &str, action: Option<&Action>, pages: &Pages) -> Fields {
    vec![
        ("label", Some(Setting::text(label))),
        ("action", action.map(|action| action.setting(pages))),
    ]
}

/// ボタンのほかのタイルを足すときに書く、省いたときと違う値。
fn usual_fields(kind: Kind) -> Fields {
    match (kind, text::language()) {
        // 出せる祝日は、日本のものだけ。
        (Kind::Calendar, language) if language != Language::Japanese => {
            vec![("holidays", Some(Setting::Switch(false)))]
        }
        _ => Vec::new(),
    }
}

fn to_name(board: Board) -> &'static str {
    Screen::Board(board).label()
}

/// 押すと開く一覧の板。
fn menu(cx: &App) -> Div {
    div()
        .w(px(190.))
        .p(px(4.))
        .font_family(style::font())
        .text_size(style::TEXT_SIZE)
        .popover_style(cx)
}

/// `menu` の1行。
fn menu_row(id: &str) -> Div {
    div()
        .size_full()
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(style::RADIUS)
        .group_hover(id.to_owned(), |row| row.bg(style::FAINT))
}

/// 選んだものの書き換え。
impl Settings {
    /// 記録しているキーと、欄に書いた文字を、設定に書く。書けなければ、理由を出して `false`。
    pub fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_written = self.write_entries(window, cx);
        // 書けなかった名前は、欄にいる間、直せるようにタブに残す。
        if is_written || !self.boards.name.is_focused(window, cx) {
            self.finish_renaming(window, cx);
        }
        is_written
    }

    /// タブの上の、名前の欄をしまう。
    pub fn finish_renaming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !mem::take(&mut self.boards.is_renaming) {
            return;
        }
        if self.boards.name.is_focused(window, cx) {
            self.boards.focus.focus(window, cx);
        }
        cx.notify();
    }

    /// `page` 番目のタブの上で、名前を書き換え始める。
    pub fn rename_tab(&mut self, page: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.turn_to(page, window, cx);
        if self.shown().is_some_and(|shown| shown.index == page) {
            self.boards.is_renaming = true;
            self.boards.name.enter(window, cx);
            cx.notify();
        }
    }

    fn write_entries(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.finish_recording(window, cx)
            && self.commit_name(window, cx)
            && self.commit_label(window, cx)
            && self.commit_target(window, cx)
            && self.commit_calendar_names(window, cx)
            && self.commit_theme_name(window, cx)
            && self.commit_colors(window, cx)
    }

    /// 見ているページ。ダッシュボードにページがなければ `None`。
    pub fn shown(&self) -> Option<Shown> {
        let board = self.board()?;
        let pages = self.config.pages_of(board)?.clone();
        let Chosen { page, tile } = match board {
            Board::Dock => self.boards.dock,
            Board::Dashboard => self.boards.dashboard,
        };
        Some(Shown {
            board,
            pages,
            index: page,
            tile,
        })
    }

    /// 見ているページを書き換える。書けなければ、`field` の所に理由を出して `false`。
    pub fn edit(
        &mut self,
        field: Field,
        edit: PageEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // 書いた文字を設定に書いても、番号は変わらない。
        let Some(shown) = self.shown().filter(|_| self.commit(window, cx)) else {
            return false;
        };
        let (board, page) = (shown.board, shown.index);
        let change = Change::Page(PageChange { board, page, edit });
        self.change(field, change, window, cx)
    }

    /// 選んだタイルを書き換える。
    pub fn edit_tile(&mut self, edit: TileEdit, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tile) = self.shown().and_then(|shown| shown.tile) {
            self.edit(Field::Board, PageEdit::Tile(tile, edit), window, cx);
        }
    }

    /// 選んだタイルを、欄に書いた文字には触れずに書き換える。書けなければ、理由を出して `false`。
    pub fn write_tile(
        &mut self,
        edit: TileEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(shown) = self.shown() else {
            return true;
        };
        let Some(tile) = shown.tile else {
            return true;
        };
        let change = Change::Page(PageChange {
            board: shown.board,
            page: shown.index,
            edit: PageEdit::Tile(tile, edit),
        });
        self.change(Field::Board, change, window, cx)
    }

    /// 見ているページのタイルを選ぶ。`None` なら、ページを選ぶ。
    pub fn choose(
        &mut self,
        tile: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(board) = self.board().filter(|_| self.commit(window, cx)) else {
            return false;
        };
        self.problem = None;
        let old = mem::replace(&mut self.boards.chosen(board).tile, tile);
        if old != tile {
            self.boards.turned.tile += 1;
        }
        self.follow_choice(window, cx);
        true
    }

    /// `index` 番目のページを見る。
    fn turn_to(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(board) = self.board()
            && self.choose(None, window, cx)
        {
            let old = mem::replace(&mut self.boards.chosen(board).page, index);
            if old != index {
                self.boards.turned.page += 1;
                self.boards.turned.tile += 1;
                self.boards.turned.is_forward = index > old;
            }
            self.boards.advice = None;
            self.boards.tabs.scroll_to_item(index);
            self.follow_choice(window, cx);
        }
    }

    /// 見ているのが `index` 番目のページでなければ、それに移る。選んだタイルは、同じページなら変えない。
    pub fn look_at(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.shown().is_some_and(|shown| shown.index != index) {
            self.turn_to(index, window, cx);
        }
    }

    /// `page` 番目のページの、`tile` 番目のタイルを選ぶ。`board` を見ていなければ、何もしない。
    pub fn look_at_tile(
        &mut self,
        board: Board,
        page: usize,
        tile: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.board() == Some(board) {
            let tile = Some(tile);
            *self.boards.chosen(board) = Chosen { page, tile };
            self.follow_choice(window, cx);
        }
    }

    /// 選んだものに、部品の値を合わせる。
    pub fn follow_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_name(window, cx);
        self.follow_button(window, cx);
        self.follow_tint(window, cx);
        cx.notify();
    }

    /// 今のページの後ろに、空のページを足して、それを見る。
    fn add_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(board) = self.board().filter(|_| self.commit(window, cx)) else {
            return;
        };
        let shown = self.shown();
        let page = shown.as_ref().map_or(0, |shown| shown.index + 1);
        let name = new_name(shown.as_ref().map(|shown| shown.pages.as_ref()));
        let edit = PageEdit::Insert(name);
        let change = Change::Page(PageChange { board, page, edit });
        if self.change(Field::Board, change, window, cx) {
            self.turn_to(page, window, cx);
        }
    }

    /// 足すタイルの、中身の一覧を出す。
    fn start_adding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = self.shown() else { return };
        // 選んでから断らないように、先に確かめる。
        match shown.page().vacancy(1, 1) {
            Some(_) => self.open_chooser(Purpose::Add(Spot::Anywhere), window, cx),
            None => self.report_full(cx),
        }
    }

    /// `spot` にタイルを足して、選ぶ。`label` と `action` は、ボタンにだけ書く。
    pub fn add(
        &mut self,
        spot: Spot,
        kind: Kind,
        label: &str,
        action: Option<&Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(shown) = self.shown() else { return };
        let (size, fields) = match kind {
            Kind::Button => (
                self.button_size(shown.board),
                button_fields(label, action, &shown.pages),
            ),
            _ => (about(kind).size, usual_fields(kind)),
        };
        let page = shown.page();
        let place = match spot {
            Spot::Anywhere => page.vacancy(size.0, size.1),
            Spot::Over(cell) => page
                .vacancies(size, 1, Some(cell))
                .and_then(|places| places.first().copied()),
            Spot::Exact(place) => Some(place),
        };
        let Some(place) = place else {
            return self.report_full(cx);
        };
        let edit = PageEdit::Add(kind, place, fields);
        if self.edit(Field::Board, edit, window, cx) {
            self.choose(Some(shown.page().tiles.len()), window, cx);
            self.boards.focus.focus(window, cx);
        }
    }

    /// 選んだタイルの中身を、場所と大きさを変えずに、別のものにする。
    pub fn swap(
        &mut self,
        kind: Kind,
        label: &str,
        action: Option<&Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((shown, tile)) = self
            .shown()
            .and_then(|shown| shown.tile.map(|tile| (shown, tile)))
        else {
            return;
        };
        // 同じ種類を選んだだけで、決めてある項目を消さない。
        if action.is_none() && shown.page().tiles[tile].widget.kind() == kind {
            return;
        }
        let fields = match kind {
            Kind::Button => button_fields(label, action, &shown.pages),
            _ => usual_fields(kind),
        };
        self.edit_tile(TileEdit::Become(kind, fields), window, cx);
    }

    /// `board` に足すボタンの、幅と高さ。
    pub fn button_size(&self, board: Board) -> (u8, u8) {
        let (width, height) = about(Kind::Button).size;
        // 左右の辺のドックでは、厚さの方向が横になる。
        match board == Board::Dock && self.config.dock.edge.is_vertical() {
            true => (height, width),
            false => (width, height),
        }
    }

    /// 選んだタイルと同じものを、空いている所に置いて、選ぶ。
    pub fn copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.boards.menu = None;
        cx.notify();
        let Some((shown, tile)) = self
            .shown()
            .and_then(|shown| shown.tile.map(|tile| (shown, tile)))
        else {
            return;
        };
        let Place { width, height, .. } = shown.page().tiles[tile].place;
        let Some(place) = shown.page().vacancy(width, height) else {
            return self.report_full(cx);
        };
        let edit = PageEdit::Tile(tile, TileEdit::Copy(place));
        if self.edit(Field::Board, edit, window, cx) {
            self.choose(Some(tile + 1), window, cx);
            // 続けて、矢印で動かせるようにする。
            self.boards.focus.focus(window, cx);
        }
    }

    /// 選んだタイルを移せる、ほかのページ。
    fn destinations(&self, shown: &Shown) -> Vec<(Board, usize, String)> {
        let boards = [Board::Dock, Board::Dashboard].into_iter();
        let pages = boards.filter_map(|board| Some((board, self.config.pages_of(board)?)));
        pages
            .flat_map(|(board, pages)| {
                let pages = pages.iter().enumerate();
                pages.map(move |(index, page)| (board, index, page.id.clone()))
            })
            .filter(|&(board, index, _)| (board, index) != (shown.board, shown.index))
            .collect()
    }

    /// 選んだタイルを、`to` の `index` 番目のページへ移して、そこで選ぶ。
    fn send(&mut self, to: Board, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.boards.is_sending = false;
        self.boards.menu = None;
        cx.notify();
        // 書きかけの文字も、一緒に移す。
        if !self.commit(window, cx) {
            return;
        }
        let (Some(shown), Some(others)) = (self.shown(), self.config.pages_of(to).cloned()) else {
            return;
        };
        let Some(tile) = shown.tile else { return };
        let moved = &shown.page().tiles[tile];
        let place = match landing_on((shown.board, &shown.pages), moved, (to, &others), index) {
            Ok(place) => place,
            Err(reason) => return self.report(Field::Board, reason, cx),
        };
        let edit = PageEdit::Tile(tile, TileEdit::MoveTo(to, index, Some(place)));
        if self.edit(Field::Board, edit, window, cx) {
            *self.boards.chosen(to) = Chosen {
                page: index,
                tile: Some(others.get(others.id(index)).tiles.len()),
            };
            self.boards.tabs.scroll_to_item(index);
            self.open_page(Screen::Board(to), window, cx);
            self.boards.focus.focus(window, cx);
        }
    }

    /// 選んだタイルを消す。
    pub fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.boards.menu = None;
        self.edit_tile(TileEdit::Remove, window, cx);
        // 押したボタンも消えるので、フォーカスの行き先がなくなる。
        self.boards.focus.focus(window, cx);
    }

    fn report_full(&mut self, cx: &mut Context<Self>) {
        self.report(Field::Board, text::board::no_empty_cell(), cx);
    }

    /// 見本の中で押したキー。`focused` は、枠のあるタイル。なければ、選んだタイルを動かすか消す。
    fn press_key(
        &mut self,
        key: &Keystroke,
        focused: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let step = Step::from_key(key);
        let is_delete = key.key == "delete" && !key.modifiers.modified();
        if step.is_none() && !is_delete {
            return;
        }
        // 別のタイルを選んでいても、変えるのは枠のあるタイル。
        if focused.is_some()
            && self.shown().is_some_and(|shown| shown.tile != focused)
            && !self.choose(focused, window, cx)
        {
            return cx.stop_propagation();
        }
        let Some((shown, tile)) = self
            .shown()
            .and_then(|shown| shown.tile.map(|tile| (shown, tile)))
        else {
            return;
        };
        // 動かせないときも、ページをスクロールさせない。
        cx.stop_propagation();
        if let Some(step) = step {
            if let Some(edit) = step.edit(shown.page(), tile) {
                self.edit_tile(edit, window, cx);
            }
        } else {
            self.remove(window, cx);
        }
    }
}

/// 引く操作。
impl Settings {
    pub fn hold(&mut self, drag: Drag, window: &mut Window, cx: &mut Context<Self>) {
        let is_ready = match drag.held {
            Held::Tile(tile) => self.choose(Some(tile), window, cx),
            // 押したときに開く。離すまで待つと、遅く感じる。
            Held::Tab(page) => {
                self.turn_to(page, window, cx);
                self.shown().is_some_and(|shown| shown.index == page)
            }
            Held::Blank { .. } => self.choose(None, window, cx),
            Held::Corner(_) | Held::Row { .. } | Held::Picture => true,
        };
        // 欄の文字を書けずに断ったときも、欄を離れる。もう一度押せば、選べる。
        self.boards.focus.focus(window, cx);
        if !is_ready {
            return;
        }
        self.boards.drag = Some(drag);
        cx.notify();
    }

    /// 見本の中の `position` で、右クリックした。タイルなら、選んで、メニューを出す。
    pub fn open_menu(
        &mut self,
        held: Held,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Held::Tile(tile) | Held::Corner(tile)) = held else {
            return;
        };
        if self.boards.drag.is_none() && self.choose(Some(tile), window, cx) {
            // メニューを閉じたら、ここに戻る。
            self.boards.focus.focus(window, cx);
            self.boards.menu = Some(position);
        }
    }

    /// 押したものを、続けてもう一度押した。タブなら、名前を書き換え始める。
    pub fn open_held(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.boards.drag.map(|drag| drag.held);
        if let Some(Held::Tab(page)) = held
            && self.boards.tapped == held
        {
            self.boards.drag = None;
            self.rename_tab(page, window, cx);
        }
    }

    /// 引いているものを `position` へ動かす。`None` なら、引くのをやめて、元に戻す。
    pub fn pull(
        &mut self,
        is_finger: bool,
        position: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        let drag = &mut self.boards.drag;
        let Some(held) = drag.as_mut().filter(|drag| drag.is_finger == is_finger) else {
            return;
        };
        match position {
            Some(position) => held.to(position),
            None => *drag = None,
        }
        cx.notify();
    }

    /// 引いていたものを、今の場所に置く。
    pub fn release(&mut self, is_finger: bool, window: &mut Window, cx: &mut Context<Self>) {
        let is_trashed = self.is_over_trash();
        let tab = self.tab_under_tile();
        let drag = self.boards.drag.take_if(|drag| drag.is_finger == is_finger);
        let (Some(drag), Some(shown)) = (drag, self.shown()) else {
            return;
        };
        cx.notify();
        if is_trashed {
            // 引いているタイルは、選んでもいる。
            return self.remove(window, cx);
        }
        if let Some(tab) = tab {
            return self.send(shown.board, tab, window, cx);
        }
        let edit = match drag.held {
            Held::Tab(from) => {
                let to = self.tab_landing(&shown, from, drag);
                if to != from {
                    self.move_page(from, to, window, cx);
                }
                return;
            }
            Held::Blank { at, is_fresh } => {
                let mini = self.mini(&shown, window);
                let spot = match mini.target(drag.held, drag.travel()) {
                    Some(place) if drag.travel() != Point::default() => Spot::Exact(place),
                    // 選んでいたタイルから離れるために押しただけなら、一覧は出さない。
                    _ if !is_fresh => return,
                    _ => Spot::Over(mini.cell(at)),
                };
                return self.open_chooser(Purpose::Add(spot), window, cx);
            }
            Held::Picture => self.realigned(drag.travel(), window),
            Held::Row { item, row } => self.sorted(&shown, item, row, drag.travel()),
            Held::Tile(tile) | Held::Corner(tile) => {
                let place = self.mini(&shown, window).target(drag.held, drag.travel());
                place.and_then(|place| shown.page().put(tile, place))
            }
        };
        if let Some(edit) = edit {
            self.edit_tile(edit, window, cx);
        }
    }

    /// 見えているタブの場所。ウィンドウの左上から数える。
    fn tab_bounds(&self, index: usize) -> Bounds<Pixels> {
        let tabs = &self.boards.tabs;
        tabs.bounds_for_item(index).unwrap_or_default() + tabs.offset()
    }

    /// 引いている `from` 番目のタブを、今離したときの番号。
    fn tab_landing(&self, shown: &Shown, from: usize, drag: Drag) -> usize {
        if drag.travel() == Point::default() {
            return from;
        }
        let centers = (0..=shown.pages.last()).map(|index| self.tab_bounds(index).center().x);
        landing_tab(centers, from, drag.position().x)
    }

    /// タイルを引いて動かしているか。押しただけなら、まだ動かしていない。
    fn is_moving(&self) -> bool {
        self.boards.drag.is_some_and(|drag| {
            matches!(drag.held, Held::Tile(_)) && drag.travel() != Point::default()
        })
    }

    /// 今離すと、引いているタイルが移るページ。見ているページのタブなら `None`。
    fn tab_under_tile(&self) -> Option<usize> {
        let position = self.boards.drag.filter(|_| self.is_moving())?.position();
        // はみ出して見えないタブは、数えない。
        if !self.boards.tabs.bounds().contains(&position) {
            return None;
        }
        let shown = self.shown()?;
        let mut tabs = 0..=shown.pages.last();
        let tab = tabs.find(|&tab| self.tab_bounds(tab).contains(&position))?;
        (tab != shown.index).then_some(tab)
    }

    /// 今離すと、引いているタイルが消えるか。
    fn is_over_trash(&self) -> bool {
        let position = self.boards.drag.map(|drag| drag.position());
        self.is_moving() && position.is_some_and(|at| self.boards.trash.get().contains(&at))
    }
}

/// 描画。
impl Settings {
    pub fn mini<'a>(&self, shown: &'a Shown, window: &Window) -> Mini<'a> {
        let actual = advice::actual(&self.config, self.topology(), shown.board);
        let height = window.viewport_size().height;
        let height = match actual.height > actual.width {
            true => height - AROUND,
            false => height * SHARE,
        };
        let space = size(style::page_width(window) - STRIP, height);
        let space = space.map(|side| side - BORDER * 2.);
        let gap = px(self.config.look.gap as f32);
        Mini::fit(shown.page(), actual, gap, space)
    }

    pub fn board_page(
        &mut self,
        board: Board,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let page = div().id("board").child(title(match board {
            Board::Dock => text::board::dock(),
            Board::Dashboard => text::board::dashboard(),
        }));
        let Some(shown) = self.shown() else {
            return page.child(self.no_pages(window, cx));
        };
        let mini = self.mini(&shown, window);
        let is_tall = mini.size().height > mini.size().width;
        let tabs = self.tabs(&shown, window, cx);
        let preview = self.preview(&shown, &mini, window, cx);
        // 増えるのは、いちばん右の列と、いちばん下の行。
        let columns = self.line_control(&shown, Line::Column, window, cx);
        let rows = self.line_control(&shown, Line::Row, window, cx);
        let turned = self.boards.turned;
        let preview = match turned.page {
            0 => preview.into_any_element(),
            count => {
                let from = if turned.is_forward { SLIDE } else { -SLIDE };
                let from = Point::new(from, px(0.));
                parts::enter(("preview", count), preview, from).into_any_element()
            }
        };
        let preview = div()
            .w(mini.size().width + BORDER * 2. + STRIP)
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().flex_none().child(preview))
                    .child(columns.ml(STRIP - style::TOUCHABLE)),
            )
            .child(rows.mr(STRIP));
        let toolbar = self.toolbar(&shown, window, cx);
        let mut width = style::page_width(window);
        if is_tall {
            width -= mini.size().width + BORDER * 2. + STRIP + ASIDE;
        }
        // 見本は、広いほうが触りやすいので、上限を付けない。
        let width = width.min(style::COLUMN);
        let panels = match shown.tile {
            Some(tile) => self.tile_panels(&shown, tile, width, window, cx),
            None => {
                let page = self.page_panel(&shown, window, cx);
                let whole = self.whole_panel(board, window, cx);
                parts::pair([page, whole], width)
            }
        };
        let turned = self.boards.turned;
        let panels = match turned.tile {
            0 => panels.into_any_element(),
            count => parts::enter(("panels", count), panels, parts::RISE).into_any_element(),
        };
        let page = page.child(tabs);
        match is_tall {
            // 下に置くと、見本と設定を一度に見られない。
            true => page.child(
                div()
                    .flex()
                    .items_start()
                    .gap(ASIDE)
                    .child(preview.flex_none())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .max_w(style::COLUMN)
                            .child(toolbar)
                            .child(panels),
                    ),
            ),
            false => page.child(preview.mx_auto()).child(
                div()
                    .max_w(style::COLUMN)
                    .child(toolbar.mt(px(4.)))
                    .child(panels),
            ),
        }
    }

    /// 見本のそばの、使い方と、選んだタイルを複製するか消すボタン。
    ///
    /// タイルを引いている間は、ボタンの代わりに、離すと消える所を出す。
    fn toolbar(&self, shown: &Shown, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let hint = match self.problem(Field::Board) {
            Some(problem) => parts::problem(problem),
            None if let Some(advice) = &self.boards.advice => div()
                .text_size(style::SMALL)
                .child(parts::told("advice", advice.clone())),
            None => parts::small(match shown.tile {
                Some(_) if self.is_moving() && shown.pages.last() > 0 => text::board::drop_on_tab(),
                Some(_) => text::board::tile_hint(),
                None => text::board::add_hint(),
            }),
        };
        let bar = div()
            .flex()
            .items_center()
            .gap(px(8.))
            // タイルを選んでも、下の設定の位置を変えない。
            .min_h(style::TOUCHABLE)
            .mb(px(8.))
            // 説明が細くなりすぎるなら、ボタンを次の行に送る。
            .flex_wrap()
            .child(hint.flex_1().min_w(px(150.)));
        if self.is_moving() {
            // 引いているタイルより手前に描いて、文字を隠さない。
            return bar.child(deferred(self.trash()).with_priority(1));
        }
        if shown.tile.is_none() {
            return bar;
        }
        let swap = pressable(
            "swap",
            text::board::swap_title(),
            parts::face("swap", text::board::swap()),
            window,
            cx,
        );
        let swap = swap.on_click(cx.listener(|settings, _, window, cx| {
            settings.open_chooser(Purpose::Swap, window, cx);
        }));
        let copy = pressable(
            text::board::copy(),
            text::board::copy_title(),
            parts::face(text::board::copy(), text::board::copy()),
            window,
            cx,
        );
        let remove = pressable(
            text::board::delete(),
            text::board::delete_title(),
            parts::danger(text::board::delete(), text::board::delete()),
            window,
            cx,
        );
        let index = shown.index;
        let face = parts::face("page-settings", text::board::page_settings());
        let back = pressable(
            "page-settings",
            text::board::page_settings(),
            face,
            window,
            cx,
        )
        .on_click(cx.listener(move |settings, _, window, cx| settings.turn_to(index, window, cx)));
        let send = self.send_menu(shown, window, cx);
        let buttons = div().flex().ml_auto().gap(px(8.)).child(back);
        let buttons = buttons
            .child(swap)
            .child(send)
            .child(copy.on_click(cx.listener(|settings, _, window, cx| settings.copy(window, cx))))
            .child(
                remove.on_click(cx.listener(|settings, _, window, cx| settings.remove(window, cx))),
            );
        bar.child(buttons)
    }

    /// 選んだタイルを移せるページの一覧の行。`id` は、一覧ごとに変える。
    fn destination_rows(
        &self,
        shown: &Shown,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut heading = None;
        let mut rows = Vec::new();
        for (board, index, name) in self.destinations(shown) {
            if heading.replace(board) != Some(board) {
                let text = text::board::move_to(to_name(board));
                let text = parts::small(text).px(px(12.)).py(px(4.));
                rows.push(text.into_any_element());
            }
            let id = format!("{id}-{board:?}-{index}");
            let label = text::board::move_to_other(to_name(board), &name);
            let row = pressable(id.clone(), label, menu_row(&id).child(name), window, cx);
            let row = row
                .w_full()
                .on_click(cx.listener(move |settings, _, window, cx| {
                    settings.send(board, index, window, cx);
                }));
            rows.push(row.into_any_element());
        }
        rows
    }

    /// 見本の中の `position` に出す、選んだタイルのメニュー。
    fn tile_menu(
        &self,
        shown: &Shown,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut row = |id, symbol, text: &'static str, name| {
            let row = menu_row(id).child(glyph(symbol, px(16.))).child(text);
            pressable(id, name, row, window, cx).w_full()
        };
        let swap = row(
            "menu-swap",
            '\u{E70F}',
            text::board::swap(),
            text::board::swap_title(),
        );
        let copy = row(
            "menu-copy",
            '\u{E8C8}',
            text::board::copy(),
            text::board::copy_title(),
        );
        let remove = row(
            "menu-remove",
            parts::TRASH,
            text::board::delete(),
            text::board::delete_title(),
        );
        let pages = self.destination_rows(shown, "menu-send", window, cx);
        let line = || div().h(px(1.)).my(px(4.)).bg(style::FAINT);
        let pages = (!pages.is_empty()).then(|| {
            div()
                .id("menu-pages")
                .max_h(px(240.))
                .overflow_y_scroll()
                .children(pages)
        });
        let menu = menu(cx)
            .child(swap.on_click(cx.listener(|settings, _, window, cx| {
                settings.boards.menu = None;
                settings.open_chooser(Purpose::Swap, window, cx);
            })))
            .child(copy.on_click(cx.listener(|settings, _, window, cx| settings.copy(window, cx))))
            .children(pages.map(|pages| div().child(line()).child(pages)))
            .child(line())
            .child(
                remove.on_click(cx.listener(|settings, _, window, cx| settings.remove(window, cx))),
            );
        let menu = Popover::new("tile-menu")
            .open(true)
            .on_open_change(cx.listener(|settings, _, _, cx| {
                settings.boards.menu = None;
                cx.notify();
            }))
            // 押すものはない。右クリックした所を、メニューの角にする。
            .trigger_with(|_, _, _| div().into_any_element())
            .content(|_, _, _| menu);
        placed(Bounds::new(position, size(px(0.), px(0.)))).child(menu)
    }

    /// 「別ページへ移動」と、行き先のページの一覧。
    fn send_menu(&self, shown: &Shown, window: &mut Window, cx: &mut Context<Self>) -> Popover {
        let rows = self.destination_rows(shown, "send", window, cx);
        let has_none = rows.is_empty();
        let menu = menu(cx)
            .id("destinations")
            .max_h(px(320.))
            .overflow_y_scroll()
            .children(rows);
        let send = parts::face("send", text::board::move_away());
        Popover::new("send-menu")
            .anchor(Anchor::TopRight)
            .open(self.boards.is_sending)
            .on_open_change(cx.listener(move |settings, &is_open, _, cx| {
                settings.boards.is_sending = is_open && !has_none;
                if is_open && has_none {
                    let reason = text::board::no_other_page();
                    settings.report(Field::Board, reason, cx);
                }
                cx.notify();
            }))
            .trigger(pressable(
                "send",
                text::board::move_title(),
                send,
                window,
                cx,
            ))
            .content(|_, _, _| menu)
    }

    /// 引いているタイルを離すと消える所。
    fn trash(&self) -> Div {
        let trash = self.boards.trash.clone();
        let (background, text) = match self.is_over_trash() {
            true => (style::DROP, style::WHITE),
            false => (style::DANGER, style::ON_DANGER),
        };
        div()
            .relative()
            .flex_none()
            .w(px(200.))
            .h(style::TOUCHABLE)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .rounded(style::RADIUS)
            .border_1()
            .border_dashed()
            .border_color(text)
            .bg(background)
            .text_color(text)
            .child(glyph(parts::TRASH, px(16.)))
            .child(text::board::drop_to_delete())
            .child(
                canvas(move |bounds, _, _| trash.set(bounds), |_, (), _, _| {})
                    .absolute()
                    .size_full(),
            )
    }

    /// ダッシュボードに、ページが1つもないとき。
    fn no_pages(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let add = parts::face("add-page", text::board::add_page());
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.))
            .py(px(48.))
            .rounded(style::CARD_RADIUS)
            .border_1()
            .border_color(style::LINE)
            .child(parts::small(text::board::dashboard_intro()))
            .child(
                pressable("add-page", text::board::add_page(), add, window, cx)
                    .on_click(cx.listener(|settings, _, window, cx| settings.add_page(window, cx))),
            )
            .children(self.problem(Field::Board).map(parts::problem))
    }

    /// ページの切り替えと、足すボタン。タブを引くと、離す所に線を出す。
    fn tabs(&self, shown: &Shown, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let lifted = self.boards.drag.and_then(|drag| match drag.held {
            Held::Tab(from) if drag.travel() != Point::default() => {
                Some((from, drag.travel().x, self.tab_landing(shown, from, drag)))
            }
            _ => None,
        });
        let tabs: Vec<_> = shown
            .pages
            .iter()
            .enumerate()
            .map(|(index, page)| {
                let is_shown = index == shown.index;
                if is_shown && self.boards.is_renaming {
                    let name = self.boards.name.draw(text::board::page_name(), window, cx);
                    return name.w(px(160.)).into_any_element();
                }
                let id = format!("page-{index}");
                let face = div()
                    .relative()
                    .h(px(34.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .rounded(style::RADIUS)
                    .text_color(style::MUTED)
                    .group_hover(id.clone(), |face| face.bg(style::SIDE_HOVER))
                    .when(is_shown, |face| {
                        face.bg(style::CARD)
                            .text_color(style::TEXT)
                            .font_weight(FontWeight::SEMIBOLD)
                            .group_hover(id.clone(), |face| face.bg(style::CARD))
                    })
                    .child(page.id.clone());
                // 離したあとの場所は、線で示す。
                let is_lifted = lifted.is_some_and(|(from, ..)| from == index);
                let face = face.when(is_lifted, |face| face.opacity(style::DISABLED));
                pressable(id, page.id.clone(), face, window, cx)
                    .role(Role::Tab)
                    .aria_position_in_set(index)
                    .aria_selected(is_shown)
                    // マウスと、引ける指は、上の層が受け取る。
                    .on_click(cx.listener(move |settings, _, window, cx| {
                        settings.turn_to(index, window, cx)
                    }))
                    .into_any_element()
            })
            .collect();
        let strip = self.boards.tabs.bounds();
        let copy = lifted.map(|(from, travel, _)| {
            let tab = self.tab_bounds(from) - strip.origin;
            placed(tab + Point::new(travel, px(0.)))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .px(px(12.))
                        .h(px(34.))
                        .flex()
                        .items_center()
                        .rounded(style::RADIUS)
                        .bg(style::FIELD)
                        .font_weight(FontWeight::SEMIBOLD)
                        .opacity(0.85)
                        .child(shown.pages.get(shown.pages.id(from)).id.clone()),
                )
        });
        let mark = lifted.filter(|(from, _, to)| from != to);
        let mark = mark.map(|(from, _, to)| {
            let tab = self.tab_bounds(to);
            let left = match from < to {
                true => tab.right() + TAB_GAP / 2.,
                false => tab.left() - TAB_GAP / 2.,
            };
            // 端では、線の全体が見えるようにする。
            let left = (left - strip.left() - MARK / 2.)
                .clamp(px(0.), (strip.size.width - MARK).max(px(0.)));
            div()
                .absolute()
                .left(left)
                .top(px(4.))
                .bottom(px(4.))
                .w(MARK)
                .rounded_full()
                .bg(style::ACCENT)
        });
        // 引いているタイルの下に隠れないように、手前に描く。
        let target = self.tab_under_tile().map(|index| {
            placed(self.tab_bounds(index) - strip.origin).child(
                div()
                    .px(px(12.))
                    .h(px(34.))
                    .flex()
                    .items_center()
                    .rounded(style::RADIUS)
                    .bg(style::ACCENT)
                    .text_color(style::ON_ACCENT)
                    .child(shown.pages.get(shown.pages.id(index)).id.clone()),
            )
        });
        let find = |settings: &Self, position, _: &Window, is_finger| {
            let tabs = &settings.boards.tabs;
            // 入りきらないタブは、指で送る。
            if is_finger && tabs.max_offset().x > px(0.) {
                return None;
            }
            let position = position + tabs.bounds().origin;
            let shown = settings.shown()?;
            let mut tabs = 0..=shown.pages.last();
            let index = tabs.find(|&tab| settings.tab_bounds(tab).contains(&position))?;
            // 名前の欄の中では、文字を選ばせる。
            let is_entry = settings.boards.is_renaming && index == shown.index;
            (!is_entry).then_some(Held::Tab(index))
        };
        let tabs = div()
            .relative()
            .min_w_0()
            .child(
                div()
                    .id("tabs")
                    .role(Role::TabList)
                    .aria_label(text::page::title())
                    .aria_size_of_set(shown.pages.last() + 1)
                    .flex()
                    .gap(TAB_GAP)
                    .track_scroll(&self.boards.tabs)
                    .overflow_x_scroll()
                    .lock_scroll_axis()
                    .children(tabs),
            )
            .child(ScrollableMask::vertical_wheel(&self.boards.tabs))
            .children(copy.map(deferred))
            .children(mark.map(|mark| deferred(mark).with_priority(1)))
            .children(target.map(|target| deferred(target).with_priority(1)))
            .child(drag::layer(find, cx));
        let add_page = parts::face("add-page", text::board::add_page_button());
        let add_page = pressable("add-page", text::board::add_page(), add_page, window, cx)
            .on_click(cx.listener(|settings, _, window, cx| settings.add_page(window, cx)));
        let add = parts::chosen("add", parts::face("add", text::board::add_tile_button()));
        let add = pressable("add", text::board::add_tile(), add, window, cx)
            .on_click(cx.listener(|settings, _, window, cx| settings.start_adding(window, cx)));
        let is_empty = shown.page().tiles.is_empty();
        let arrange = parts::face("arrange", text::board::arrange())
            .when(is_empty, |face| face.opacity(style::DISABLED));
        let arrange = pressable("arrange", text::board::arrange_title(), arrange, window, cx)
            .disabled(is_empty)
            .on_click(cx.listener(|settings, _, window, cx| settings.arrange(window, cx)));
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .mb(px(8.))
            .child(tabs)
            .child(add_page)
            .child(div().flex_1())
            .child(arrange)
            .child(add)
    }

    /// 並びの見本。タイルを引いて動かす。
    fn preview(
        &mut self,
        shown: &Shown,
        mini: &Mini,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let page = shown.page();
        let theme = Theme::shown(&self.config.look, cx);
        let radius = theme.radius * mini.scale;
        self.boards
            .icons
            .fit(mini.size(), theme.tile_gap, window.scale_factor());
        // 模様の細かさも、見本の縮尺に合わせる。
        let scale = window.scale_factor() * mini.scale;
        self.boards.pictures.fit(mini.size(), theme.tile_gap, scale);

        // 引いているタイルと、置く場所。
        let lifted = self.boards.drag.and_then(|drag| {
            let travel = drag.travel();
            let place = mini.target(drag.held, travel)?;
            // 押しただけでは、まだ動かさない。
            (travel != Point::default()).then_some((shown.tile?, drag.held, travel, place))
        });
        // 空いている所に、これから足すタイルの場所。
        let held = self.boards.drag.filter(|drag| {
            matches!(drag.held, Held::Blank { .. }) && drag.travel() != Point::default()
        });
        let drawn = match self.boards.adding_to() {
            Some(Spot::Exact(place)) => Some(place),
            _ => held.and_then(|drag| mini.target(drag.held, drag.travel())),
        };
        // 板の色は利用者が選ぶので、枠の色は、板に合わせて変える。
        let [accent, problem, line] = [style::ACCENT, style::PROBLEM, theme.other_dot]
            .map(|color| theme.visible_on_board(color));
        let range = drawn.map(|place| {
            placed(mini.bounds(place))
                .rounded(radius)
                .border_2()
                .border_color(accent)
                .bg(accent.alpha(0.25))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .px(px(8.))
                        .rounded(style::RADIUS)
                        // 枠とも板とも関係のない、いつも同じ組み合わせ。どの板でも読める。
                        .bg(style::SIDE)
                        .text_color(style::WHITE)
                        .text_size(style::TITLE)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("{}×{}", place.width, place.height)),
                )
        });
        let lifted_tile = lifted.map(|(tile, ..)| tile);
        // 見本の外の、離すと別のことが起きる所にいるか。
        let is_leaving = self.is_over_trash() || self.tab_under_tile().is_some();
        let Grid { columns, rows } = page.grid;
        let cells = (1..=rows).flat_map(|row| {
            (1..=columns).map(move |column| Place {
                column,
                row,
                width: 1,
                height: 1,
            })
        });
        let empty = cells
            .filter(|&cell| page.is_free(cell, lifted_tile))
            .enumerate()
            // 足す範囲の中に線が残ると、大きさの数字と重なる。
            .filter(|(_, cell)| drawn.is_none_or(|drawn| !drawn.overlaps(*cell)))
            .map(|(index, cell)| {
                placed(mini.bounds(cell))
                    .id(("blank", index))
                    .cursor_crosshair()
                    .hover(|cell| cell.border_color(accent).bg(accent.alpha(0.15)))
                    .rounded(radius)
                    .border_1()
                    .border_dashed()
                    .border_color(line)
            });
        // 板に合わせた色は、タイルに溶けることがある。内側に、枠と反対の明るさの線を添える。
        let outline = |bounds: Bounds<Pixels>, color| {
            let line = div()
                .size_full()
                .rounded(radius + px(1.))
                .border_1()
                .border_color(theme::on(color));
            placed(bounds.dilate(OUTSET))
                .rounded(radius + OUTSET)
                .border_2()
                .border_color(color)
                .child(line)
        };
        // ほかのアプリから引いてきたファイルを、離すと置く場所。
        let aimed: Vec<_> = match self.aimed(shown, mini, cx) {
            Some(Aim::Tile(tile)) => vec![page.tiles[tile].place],
            Some(Aim::Places(places)) => places,
            None => Vec::new(),
        };
        let aimed = aimed
            .into_iter()
            .map(|place| outline(mini.bounds(place), accent));
        let aimed: Vec<_> = aimed.collect();
        let board = div()
            .id("tiles")
            .role(Role::ListBox)
            .aria_label(text::board::tiles())
            .aria_size_of_set(page.tiles.len())
            .track_focus(&self.boards.focus)
            .on_drag_move(
                cx.listener(|settings, event: &DragMoveEvent<ExternalPaths>, _, cx| {
                    let count = event.drag(cx).paths().len();
                    // `mini` の位置は、縁の内側から数える。
                    let position = event.event.position - event.bounds.origin;
                    let position = position.map(|side| side - BORDER);
                    let is_over = event.bounds.contains(&event.event.position);
                    settings.fly_over(is_over.then_some(Over { position, count }), cx);
                }),
            )
            .on_drop(cx.listener(|settings, files: &ExternalPaths, window, cx| {
                settings.drop_files(files.paths(), window, cx);
            }))
            // 下の設定にいるときのキーは、受け取らない。
            .on_key_down(cx.listener(|settings, event: &KeyDownEvent, window, cx| {
                settings.press_key(&event.keystroke, None, window, cx);
            }))
            .relative()
            .w(mini.size().width + BORDER * 2.)
            .h(mini.size().height + BORDER * 2.)
            .rounded(style::CARD_RADIUS)
            .border(BORDER)
            .border_color(style::LINE)
            .bg(theme.board())
            .font_family(theme.face.name)
            // 空いている所を押すと、ページを選ぶ。
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|settings, _, window, cx| {
                    settings.choose(None, window, cx);
                }),
            )
            .children(empty);
        let faces: Vec<_> = (0..page.tiles.len())
            .filter(|&index| Some(index) != lifted_tile)
            .map(|index| {
                let bounds = mini.bounds(page.tiles[index].place);
                self.face(shown, index, bounds, radius, window, cx)
            })
            .collect();
        let (frame, mark, lifted) = match lifted {
            Some((tile, held, travel, place)) => {
                let bounds = match held {
                    Held::Corner(_) => mini.bounds(place),
                    _ => mini.bounds(page.tiles[tile].place) + travel,
                };
                let opacity = if is_leaving { 0.4 } else { 0.85 };
                let face = self.face(shown, tile, bounds, radius, window, cx);
                // 見本の外まで引いても、ほかの部品の下に隠れないように、最後に描く。
                let face = deferred(face.opacity(opacity));
                let color = match page.landing(tile, place) {
                    Landing::Blocked => problem,
                    Landing::Free | Landing::Swap(_) => accent,
                };
                let frame = (!is_leaving).then(|| outline(mini.bounds(place), color));
                (frame, None, Some(face))
            }
            None => {
                let bounds = shown.tile.map(|tile| mini.bounds(page.tiles[tile].place));
                let mark = bounds.map(|bounds| {
                    // つまみは、タイルの絵や写真に重なるので、縁を付ける。
                    outline(bounds, accent).child(
                        div()
                            .absolute()
                            .right(-OUTSET)
                            .bottom(-OUTSET)
                            .size(px(10.))
                            .rounded(px(2.))
                            .border_1()
                            .border_color(theme::on(accent))
                            .bg(accent),
                    )
                });
                (None, mark, None)
            }
        };
        let find = |settings: &Self, position, window: &Window, _| {
            let shown = settings.shown()?;
            let mini = settings.mini(&shown, window);
            let blank = || mini.blank(position, shown.tile.is_none());
            mini.at(position, shown.tile).or_else(blank)
        };
        let menu = self.boards.menu.filter(|_| shown.tile.is_some());
        let menu = menu.map(|position| self.tile_menu(shown, position, window, cx));
        board
            .children(faces)
            .children(frame)
            .children(mark)
            .children(lifted)
            .children(aimed)
            .children(range)
            .child(drag::layer(find, cx))
            .children(menu)
    }

    /// 見本の中の `bounds` に置いた、`index` 番目のタイル。
    fn face(
        &mut self,
        shown: &Shown,
        index: usize,
        bounds: Bounds<Pixels>,
        radius: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let tile = &shown.page().tiles[index];
        let theme = Theme::shown(&self.config.look, cx);
        let theme = theme.with(&self.shown_colors(shown, index, cx));
        let about = about(tile.widget.kind());
        let scale = window.scale_factor();
        let mut whole = None;
        let (picture, name, side) = match &tile.widget {
            Widget::Button(button) => {
                let face = Face::fit(bounds.size, true);
                let picture = self.boards.icons.picture(button, face.picture, scale, cx);
                let face = Face::fit(bounds.size, picture.is_some());
                (picture, button.label.clone(), face)
            }
            Widget::Media { .. }
            | Widget::Picture(_)
            | Widget::Volume
            | Widget::Microphone
            | Widget::Brightness
            | Widget::Timer(_)
            | Widget::Agents { .. }
            | Widget::View(_) => {
                if let Widget::Picture(picture) = &tile.widget {
                    whole = self.picture_face(picture, bounds.size, radius, scale, cx);
                }
                let face = Face::fit(bounds.size, true);
                let picture = div()
                    .text_color(theme.accent)
                    .child(glyph(about.symbol, face.picture));
                (Some(picture.into_any_element()), about.name.into(), face)
            }
        };
        let (focus, is_marked) = parts::focus(("tile", index).into(), window, cx);
        let is_chosen = shown.tile == Some(index);
        let face = material::raised(material::tile(placed(bounds), &theme), &theme);
        parts::reachable(face.id(("tile", index)), &focus, window, cx)
            .role(Role::ListBoxOption)
            .aria_label(match name.is_empty() {
                true => about.name.into(),
                false => name.clone(),
            })
            .aria_selected(is_chosen)
            .aria_position_in_set(index)
            // マウスで選んだときのフォーカスは、見本の全体にある。選んだタイルを読ませる。
            .when(is_chosen && self.boards.focus.is_focused(window), |tile| {
                tile.aria_active_descendant()
            })
            .track_focus(&focus.tab_stop(true))
            .flex_col()
            .gap(Face::GAP)
            .rounded(radius)
            .text_color(theme.text)
            .text_size(Face::TEXT)
            .line_height(Face::LINE)
            .cursor_grab()
            .when(is_marked, |tile| tile.focus_ring_style(window, cx))
            .on_key_down(
                cx.listener(move |settings, event: &KeyDownEvent, window, cx| {
                    settings.press_key(&event.keystroke, Some(index), window, cx);
                }),
            )
            // マウスと指は、上の層が受け取る。ここに届くのは、キーボードだけ。
            .on_click(cx.listener(move |settings, _, window, cx| {
                settings.choose(Some(index), window, cx);
            }))
            .children(picture.filter(|_| whole.is_none()))
            .children(
                (side.lines > 0 && !name.is_empty() && whole.is_none()).then(|| {
                    div()
                        .w_full()
                        .px(px(2.))
                        .text_center()
                        .map(|text| match side.lines {
                            1 => text.truncate(),
                            lines => text.line_clamp(lines).text_ellipsis(),
                        })
                        .child(name)
                }),
            )
            .children(whole)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gpui::Keystroke;

    use super::*;
    use crate::{config, ui::tile::tests::page};

    /// `[名前, 時計の列…]` のページが並ぶ設定。
    fn pages(pages: &[(&str, &[u8])]) -> Arc<Pages> {
        let mut text = String::from("version = 1\n");
        for (id, columns) in pages {
            text += &format!("[[pages]]\nid = \"{id}\"\n");
            for column in *columns {
                text += &format!(
                    "[[pages.tiles]]\nwidget = \"clock\"\npos = [{column}, 1]\nspan = [1, 1]\n"
                );
            }
        }
        config::parse(&text, Path::new("")).unwrap().pages
    }

    #[test]
    fn tab_lands_where_its_neighbors_are_passed() {
        let landing = |from, x| landing_tab([20., 60., 120.].map(px).into_iter(), from, px(x));
        for (from, x, to) in [
            (0, 30., 0),
            (0, 61., 1),
            (0, 500., 2),
            (2, 100., 2),
            (2, 59., 1),
            (2, -50., 0),
            (1, 60., 1),
        ] {
            assert_eq!(landing(from, x), to, "{from} を {x} へ");
        }
    }

    #[test]
    fn tile_is_sent_only_where_it_fits_as_it_is() {
        let text = "version = 1
[[pages]]
id = \"a\"
[[pages.tiles]]
widget = \"clock\"
pos = [1, 1]
span = [2, 2]
[[pages.tiles]]
widget = \"button\"
pos = [3, 1]
label = \"\"
action = { type = \"page\", to = \"b\" }
[[pages]]
id = \"b\"
grid = { columns = 3, rows = 2 }
[[pages.tiles]]
widget = \"clock\"
pos = [1, 1]
[[dashboard.pages]]
id = \"b\"
grid = { columns = 1, rows = 6 }
";
        let config = config::parse(text, Path::new("")).unwrap();
        let send = |tile: usize, to| {
            let (dock, others) = (&config.pages, config.pages_of(to).unwrap());
            let index = others.last();
            let tile = &dock.get(dock.id(0)).tiles[tile];
            landing_on((Board::Dock, dock), tile, (to, others), index)
                .map(|place| [place.column, place.row, place.width, place.height])
        };
        assert_eq!(send(0, Board::Dock), Ok([2, 1, 2, 2]));
        let narrow = send(0, Board::Dashboard).unwrap_err();
        assert!(narrow.contains("幅 2、高さ 2 の空き"), "{narrow}");
        assert_eq!(send(1, Board::Dock), Ok([2, 1, 1, 1]));
        let other = send(1, Board::Dashboard).unwrap_err();
        assert!(other.contains("「b」のページを開くボタン"), "{other}");
    }

    #[test]
    fn choice_stays_on_the_same_page_and_tile() {
        let old = pages(&[("a", &[1, 2, 3]), ("b", &[])]);
        let follow = |page, tile, new: &[(&str, &[u8])]| {
            let chosen = Chosen { page, tile }.follow(Some(&old), Some(&pages(new)));
            (chosen.page, chosen.tile)
        };
        // 順番と、名前と、場所が変わった。
        assert_eq!(
            follow(0, Some(1), &[("b", &[]), ("a", &[1, 2, 3])]),
            (1, Some(1))
        );
        assert_eq!(
            follow(0, Some(1), &[("c", &[1, 2, 3]), ("b", &[])]),
            (0, Some(1))
        );
        assert_eq!(
            follow(0, Some(1), &[("a", &[1, 9, 3]), ("b", &[])]),
            (0, Some(1))
        );
        // 前のタイルが消えたか、選んだタイルが消えた。
        assert_eq!(
            follow(0, Some(1), &[("a", &[2, 3]), ("b", &[])]),
            (0, Some(0))
        );
        assert_eq!(follow(0, Some(1), &[("a", &[1, 3]), ("b", &[])]), (0, None));
        // 見ていたページが消えた。
        assert_eq!(follow(1, None, &[("a", &[1, 2, 3])]), (0, None));
        assert_eq!(follow(0, Some(0), &[("b", &[])]), (0, None));
    }

    #[test]
    fn choice_starts_over_when_the_dashboard_goes_away() {
        let old = pages(&[("a", &[1]), ("b", &[1])]);
        let chosen = Chosen {
            page: 1,
            tile: Some(0),
        };
        assert_eq!(chosen.follow(Some(&old), None), Chosen::default());
        assert_eq!(chosen.follow(None, Some(&old)).tile, None);
    }

    #[test]
    fn new_page_never_takes_a_used_name() {
        assert_eq!(new_name(None), "ページ1");
        assert_eq!(new_name(Some(&pages(&[("main", &[])]))), "ページ2");
        let used = pages(&[("ページ2", &[]), ("ページ4", &[]), ("main", &[])]);
        assert_eq!(new_name(Some(&used)), "ページ5");
    }

    #[test]
    fn arrows_move_the_tile_and_shift_resizes_it() {
        // 2枚目は、1枚目と同じ大きさ。3枚目は大きい。
        let page = page(6, 2, &[[2, 1, 1, 1], [3, 1, 1, 1], [4, 1, 2, 2]]);
        let edit = |key: &'static str, tile| {
            let key = Keystroke::parse(key).unwrap();
            Step::from_key(&key).and_then(|step| step.edit(&page, tile))
        };
        let place = |place: [u8; 4]| {
            let [column, row, width, height] = place;
            Some(TileEdit::Place(Place {
                column,
                row,
                width,
                height,
            }))
        };
        assert_eq!(edit("left", 0), place([1, 1, 1, 1]));
        assert_eq!(edit("down", 0), place([2, 2, 1, 1]));
        assert_eq!(edit("right", 0), Some(TileEdit::SwapWith(1)));
        assert_eq!(edit("right", 1), None, "大きさの違うタイル");
        assert_eq!(edit("up", 0), None, "グリッドの外");
        assert_eq!(edit("shift-down", 0), place([2, 1, 1, 2]));
        assert_eq!(edit("shift-left", 0), None, "1マスより小さい");
        assert_eq!(edit("shift-left", 2), place([4, 1, 1, 2]));
        assert_eq!(edit("ctrl-left", 0), None);
        assert_eq!(edit("a", 0), None);
    }
}
