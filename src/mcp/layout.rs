//! 今の並びを JSON で見せ、頼まれた並びを設定に書く。
//!
//! 渡すのは、並びと、タイルの項目だけ。予定の URL、起動するコマンドと引数、送るキーは、見せないし、受け取らない。

use std::path::Path;

use gpui::{Pixels, Size};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{
    options::{self, Apps},
    revision,
};
use crate::{
    advice::{self, Sheet, sight},
    config::{
        self, Action, Board, Change, Config, ConfigError, Dashboard, Fields, Grid, Kind, Page,
        PageChange, PageEdit, Pages, Place, Plugin, Tile, TileColors, TileEdit, Widget,
    },
    surface::Topology,
    theme::Theme,
    ui::tile,
    widgets::items,
};

const BOARDS: [Board; 2] = [Board::Dock, Board::Dashboard];

/// ページの名前の長さの上限。
const LONGEST: usize = 40;
/// 1回に並べられる枚数の上限。
const MOST: usize = 100;

/// 並びを読み書きするのに要るもの。
pub struct Context<'a> {
    /// 設定ファイルの中身。
    pub text: &'a str,
    /// 設定ファイルのあるフォルダー。
    pub folder: &'a Path,
    pub topology: Option<&'a Topology>,
    pub apps: Apps<'a>,
}

/// `change_layout` の引数。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wanted {
    revision: String,
    #[serde(default)]
    pages: Vec<WantedPage>,
    #[serde(default)]
    remove: Vec<String>,
    #[serde(default)]
    remove_pages: Vec<String>,
    #[serde(default)]
    pub check_only: bool,
}

impl Wanted {
    /// 数が、ページの決まりの中にあるか。
    fn check(&self) -> Result<(), String> {
        let sides = 1..=Grid::MAX;
        let mut numbers = self.pages.iter().flat_map(|page| {
            let tiles = page.tiles.iter();
            let corners = tiles.flat_map(|tile| tile.pos.into_iter().chain(tile.span).flatten());
            page.columns.into_iter().chain(page.rows).chain(corners)
        });
        if !numbers.all(|number| sides.contains(&number)) {
            return Err(format!(
                "columns、rows、pos、span は、1 から {} までにしてください",
                Grid::MAX
            ));
        }
        let count: usize = self.pages.iter().map(|page| page.tiles.len()).sum();
        match count > MOST {
            true => Err(format!("1回に並べられるのは、{MOST} 枚までです")),
            false => Ok(()),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WantedPage {
    page: String,
    columns: Option<u8>,
    rows: Option<u8>,
    #[serde(default)]
    arrange: bool,
    tiles: Vec<WantedTile>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WantedTile {
    tile: Option<String>,
    kind: Option<String>,
    pos: Option<[u8; 2]>,
    span: Option<[u8; 2]>,
    #[serde(default)]
    options: Map<String, Value>,
}

fn board_name(board: Board) -> &'static str {
    match board {
        Board::Dock => "dock",
        Board::Dashboard => "dashboard",
    }
}

fn page_name(board: Board, id: &str) -> String {
    format!("{}/{id}", board_name(board))
}

/// 今の並びの全部。
pub fn describe(context: &Context) -> Result<Value, String> {
    let config = read(context.text, context.folder)?;
    let pages = pages(&config, context.topology);
    let pages: Vec<_> = pages.into_iter().map(|(_, page)| page).collect();
    Ok(json!({
        "revision": revision(context.text),
        "pages": pages,
        "not_set_up": not_set_up(&config),
    }))
}

/// `before` から `after` で変わったページ。
pub fn differences(context: &Context, before: &str, after: &str) -> Result<Vec<Value>, String> {
    let read = |text| read(text, context.folder);
    let (before, after) = (read(before)?, read(after)?);
    let seen = |config| pages(config, context.topology);
    let (before, after) = (seen(&before), seen(&after));
    let new = after.into_iter().filter(|page| !before.contains(page));
    Ok(new.map(|(_, page)| page).collect())
}

/// 利用者がまだ支度をしていないので、置いても中身の出ない種類。
fn not_set_up(config: &Config) -> Vec<&'static str> {
    use Plugin::{ClaudeCode, Codex, Orca, T3Code};
    let has = |plugins: &[Plugin]| plugins.iter().any(|plugin| config.plugins.contains(plugin));
    let ready = [
        (Kind::Events, !config.calendars.is_empty()),
        (Kind::Agents, has(&[ClaudeCode, Codex, Orca, T3Code])),
        (Kind::Usage, has(&[Codex, Orca, T3Code])),
        // 画像は、タイルごとに利用者が選ぶ。
        (Kind::Picture, false),
    ];
    let missing = ready.into_iter().filter(|(_, is_ready)| !is_ready);
    missing.map(|(kind, _)| kind.name()).collect()
}

/// すべてのページの、名前と中身。
fn pages(config: &Config, topology: Option<&Topology>) -> Vec<(String, Value)> {
    let theme = Theme::new(&config.look);
    let mut found = Vec::new();
    for board in BOARDS {
        let Some(pages) = config.pages_of(board) else {
            continue;
        };
        let area = advice::actual(config, topology, board);
        for page in pages.iter() {
            let name = page_name(board, &page.id);
            let shown = describe_page(&name, page, pages, area, &theme);
            found.push((name, shown));
        }
    }
    found
}

fn describe_page(
    name: &str,
    page: &Page,
    pages: &Pages,
    area: Size<Pixels>,
    theme: &Theme,
) -> Value {
    let Grid { columns, rows } = page.grid;
    let mut empty = usize::from(columns) * usize::from(rows);
    let mut tiles = Vec::new();
    for (index, tile) in page.tiles.iter().enumerate() {
        let place = tile.place;
        empty -= usize::from(place.width) * usize::from(place.height);
        let size = tile::bounds(place, page.grid, area, theme.tile_gap).size;
        let mut shown = json!({
            "tile": format!("{name}/{index}"),
            "kind": tile.widget.kind().name(),
            "pos": [place.column, place.row],
            "span": [place.width, place.height],
            "size_px": pair(size),
        });
        let options = options::shown(&tile.widget, pages);
        if !options.is_empty() {
            shown["options"] = options.into();
        }
        if let Some(lost) = sight(&tile.widget, size, theme).lost {
            shown["not_shown"] = lost.into();
        }
        tiles.push(shown);
    }
    json!({
        "page": name,
        "size_px": pair(area),
        "columns": columns,
        "rows": rows,
        "empty_cells": empty,
        "tiles": tiles,
    })
}

fn pair(size: Size<Pixels>) -> [i32; 2] {
    [size.width, size.height].map(|side| side.as_f32().round() as i32)
}

fn read(text: &str, folder: &Path) -> Result<Config, String> {
    let error = |error: ConfigError| format!("設定ファイルに誤りがあります: {error}");
    config::parse(text, folder).map_err(error)
}

fn message(error: ConfigError) -> String {
    error.message().to_owned()
}

/// タイルの見分け方。並べている間に、ページも番号も変わる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    /// 今あるタイルの、ページの番号と、その中での番号。
    Old(usize, usize),
    /// 頼まれたページの番号と、その中での番号。
    New(usize, usize),
}

/// 並べている途中のページ。
struct Draft {
    board: Board,
    id: String,
    /// 設定に書いてある順。
    tiles: Vec<Key>,
}

/// 並べている途中の設定。`pages` は、いつも `text` と同じ並びにする。
struct Drafts<'a> {
    context: &'a Context<'a>,
    text: String,
    /// ドックのページと、ダッシュボードのページ。それぞれの中では、並ぶ順。
    pages: Vec<Draft>,
}

impl Drafts<'_> {
    fn edit(&mut self, page: usize, edit: PageEdit) -> Result<(), String> {
        let change = Change::Page(PageChange {
            board: self.pages[page].board,
            page: self.number(page),
            edit,
        });
        self.text = change.apply(&self.text).map_err(message)?;
        Ok(())
    }

    /// `page` が、ドックかダッシュボードの中で何番目か。
    fn number(&self, page: usize) -> usize {
        let board = self.pages[page].board;
        let before = self.pages[..page].iter();
        before.filter(|other| other.board == board).count()
    }

    /// `find` と同じ。なければ `Err`。
    fn page(&self, name: &str) -> Result<usize, String> {
        let page = self.find(name)?;
        page.ok_or_else(|| format!("「{name}」というページはありません"))
    }

    /// `name` のページ。名前は `dock/…` か `dashboard/…`。
    fn find(&self, name: &str) -> Result<Option<usize>, String> {
        let (board, id) = split(name)?;
        let is = |page: &Draft| page.board == board && page.id == id;
        Ok(self.pages.iter().position(is))
    }

    /// 空のページを、いちばん後ろに足す。
    fn insert(&mut self, name: &str) -> Result<(), String> {
        let (board, id) = split(name)?;
        if !config::is_plain_line(id, LONGEST) {
            return Err(format!(
                "ページの名前は、{LONGEST} 文字までの1行にしてください"
            ));
        }
        self.pages.push(Draft {
            board,
            id: id.to_owned(),
            tiles: Vec::new(),
        });
        self.edit(self.pages.len() - 1, PageEdit::Insert(id.to_owned()))
    }

    /// `key` のタイルの、今のページと番号。
    fn at(&self, key: Key) -> Option<(usize, usize)> {
        let mut pages = self.pages.iter().enumerate();
        pages.find_map(|(page, draft)| {
            let tile = draft.tiles.iter().position(|tile| *tile == key)?;
            Some((page, tile))
        })
    }

    fn edit_tile(&mut self, key: Key, edit: TileEdit) -> Result<(), String> {
        let Some((page, tile)) = self.at(key) else {
            return Ok(());
        };
        self.edit(page, PageEdit::Tile(tile, edit))
    }

    fn remove(&mut self, key: Key) -> Result<(), String> {
        self.edit_tile(key, TileEdit::Remove)?;
        if let Some((page, tile)) = self.at(key) {
            self.pages[page].tiles.remove(tile);
        }
        Ok(())
    }

    /// `key` のタイルを、`page` の最後のタイルにする。もうそのページにあれば、何もしない。
    fn move_to(&mut self, key: Key, page: usize) -> Result<(), String> {
        let Some((from, tile)) = self.at(key).filter(|(from, _)| *from != page) else {
            return Ok(());
        };
        let to = TileEdit::MoveTo(self.pages[page].board, self.number(page), None);
        self.edit(from, PageEdit::Tile(tile, to))?;
        self.pages[from].tiles.remove(tile);
        self.pages[page].tiles.push(key);
        Ok(())
    }

    /// `page` のタイルを、`order` の順をできるだけ保って、おすすめの大きさで並べる。入りきらないものは、
    /// すぐ後ろに足すページに置く。
    fn arrange(&mut self, page: usize, order: &[Key], grid: Grid) -> Result<(), String> {
        if order.is_empty() {
            return Ok(());
        }
        let context = self.context;
        let config = read(context.text, context.folder)?;
        let board = self.pages[page].board;
        let widgets = config::widgets(&self.text, context.folder, board).map_err(message)?;
        let widgets = &widgets[self.number(page)];
        let theme = Theme::new(&config.look);
        let sheet = Sheet {
            grid,
            area: advice::actual(&config, context.topology, board),
            gap: theme.tile_gap,
            theme: &theme,
        };
        let tiles = &self.pages[page].tiles;
        let index = |key: &Key| tiles.iter().position(|tile| tile == key);
        let order: Vec<_> = order.iter().filter_map(index).collect();
        let sorted: Vec<&Widget> = order.iter().map(|&tile| &widgets[tile]).collect();
        let plan = sheet.arrange(&sorted);
        let mut places = plan.places.clone();
        for (&tile, place) in order.iter().zip(&plan.places) {
            places[tile] = *place;
        }
        let ids = self.pages.iter().filter(|other| other.board == board);
        let names = advice::new_names(ids.map(|other| other.id.as_str()), plan.added());
        let empty = |id: &String| Draft {
            board,
            id: id.clone(),
            tiles: Vec::new(),
        };
        let mut added: Vec<_> = names.iter().map(empty).collect();
        let edit = PageEdit::Arrange {
            places: places.clone(),
            names,
        };
        self.edit(page, edit)?;
        let mut kept = Vec::new();
        for (key, (to, _)) in self.pages[page].tiles.drain(..).zip(places) {
            match to.checked_sub(1) {
                Some(to) => added[to].tiles.push(key),
                None => kept.push(key),
            }
        }
        self.pages[page].tiles = kept;
        self.pages.splice(page + 1..page + 1, added);
        Ok(())
    }

    /// ページの列と行を、頼まれた数にする。書いてなければ、今のままか、同じ並びの最初のページと同じ。
    fn set_grid(
        &mut self,
        page: usize,
        wanted: &WantedPage,
        config: &Config,
    ) -> Result<Grid, String> {
        let draft = &self.pages[page];
        let pages = config.pages_of(draft.board);
        let old = pages.and_then(|pages| pages.iter().find(|page| page.id == draft.id));
        let first = pages.and_then(|pages| pages.iter().next());
        let usual = old.or(first).map_or(Dashboard::GRID, |page| page.grid);
        let grid = Grid {
            columns: wanted.columns.unwrap_or(usual.columns),
            rows: wanted.rows.unwrap_or(usual.rows),
        };
        if old.map(|page| page.grid) != Some(grid) {
            self.edit(page, PageEdit::Grid(grid))?;
        }
        Ok(grid)
    }
}

/// `dock/…` か `dashboard/…` を、並びと、残りに分ける。
fn split(name: &str) -> Result<(Board, &str), String> {
    let found = name.split_once('/').and_then(|(board, rest)| {
        let board = BOARDS.into_iter().find(|&it| board_name(it) == board)?;
        (!rest.trim().is_empty()).then_some((board, rest))
    });
    found.ok_or_else(|| {
        format!("「{name}」は、「dock/ページの名前」か「dashboard/ページの名前」の形にしてください")
    })
}

/// 今あるタイル。1回ずつだけ使わせる。
struct Tiles<'a> {
    pages: Vec<(Board, &'a Page)>,
    used: Vec<(usize, usize)>,
}

impl Tiles<'_> {
    /// `name` のページの番号。
    fn find(&self, name: &str) -> Option<usize> {
        let (board, id) = split(name).ok()?;
        let is = |page: &(Board, &Page)| page.0 == board && page.1.id == id;
        self.pages.iter().position(is)
    }

    fn use_up(&mut self, name: &str) -> Result<(usize, usize), String> {
        let found = name.rsplit_once('/').and_then(|(page, tile)| {
            let page = self.find(page)?;
            let tile: usize = tile.parse().ok()?;
            (tile < self.pages[page].1.tiles.len()).then_some((page, tile))
        });
        let found = found.ok_or_else(|| {
            format!("「{name}」というタイルはありません。get_layout の tile の値を使ってください")
        })?;
        if self.used.contains(&found) {
            return Err(format!("「{name}」が2回出てきます"));
        }
        self.used.push(found);
        Ok(found)
    }

    fn get(&self, page: usize, tile: usize) -> &Tile {
        &self.pages[page].1.tiles[tile]
    }

    /// `pages` のタイルのうち、まだ使っていないものの名前。
    fn forgotten(&self, pages: &[usize]) -> Vec<String> {
        let tiles = pages.iter().flat_map(|&page| {
            let count = self.pages[page].1.tiles.len();
            (0..count).map(move |tile| (page, tile))
        });
        tiles
            .filter(|tile| !self.used.contains(tile))
            .map(|(page, tile)| {
                let (board, page) = self.pages[page];
                format!("{}/{tile}", page_name(board, &page.id))
            })
            .collect()
    }
}

/// 頼まれたページに置く1枚。
struct Asked {
    key: Key,
    /// 足すタイルなら、その種類。
    kind: Option<Kind>,
    fields: Fields,
}

/// `wanted` のとおりに並べた、設定の中身。
pub fn apply(context: &Context, wanted: &Wanted) -> Result<String, String> {
    if wanted.revision != revision(context.text) {
        return Err(
            "revision が今のものと違います。読んだあとに設定が変わったので、get_layout で読み直して\
             ください"
                .into(),
        );
    }
    wanted.check()?;
    let config = read(context.text, context.folder)?;
    let mut tiles = Tiles {
        pages: Vec::new(),
        used: Vec::new(),
    };
    for board in BOARDS {
        let pages = config.pages_of(board).into_iter();
        let pages = pages.flat_map(|pages| pages.iter().map(|page| (board, page)));
        tiles.pages.extend(pages);
    }
    let draft = |(index, (board, page)): (usize, &(Board, &Page))| Draft {
        board: *board,
        id: page.id.clone(),
        tiles: (0..page.tiles.len())
            .map(|tile| Key::Old(index, tile))
            .collect(),
    };
    let mut drafts = Drafts {
        context,
        text: context.text.to_owned(),
        pages: tiles.pages.iter().enumerate().map(draft).collect(),
    };

    let removed = wanted.remove.iter().map(|name| tiles.use_up(name));
    let removed: Vec<_> = removed.collect::<Result<_, _>>()?;
    let mut asked = Vec::new();
    for (page, sheet) in wanted.pages.iter().enumerate() {
        let read = sheet.tiles.iter().enumerate();
        let read =
            read.map(|(index, tile)| read_tile(tile, Key::New(page, index), &mut tiles, context));
        asked.push(read.collect::<Result<Vec<_>, _>>()?);
    }
    // 書き忘れたタイルが、黙って消えたり、ほかのタイルに隠れたりしないようにする。
    let forgotten = tiles.forgotten(&touched(&drafts, wanted)?);
    if !forgotten.is_empty() {
        return Err(format!(
            "{} が抜けています。残すなら tiles に、消すなら remove に入れてください",
            forgotten.join("、")
        ));
    }

    for (page, tile) in removed {
        drafts.remove(Key::Old(page, tile))?;
    }
    for sheet in &wanted.pages {
        if drafts.find(&sheet.page)?.is_none() {
            drafts.insert(&sheet.page)?;
        }
    }
    // 先に、どのページにも、置くタイルをそろえる。出ていくタイルが残っている間は、並べ直せない。
    let mut grids = Vec::new();
    for (sheet, asked) in wanted.pages.iter().zip(&asked) {
        grids.push(gather(&mut drafts, sheet, asked, &config)?);
    }
    for ((sheet, asked), grid) in wanted.pages.iter().zip(&asked).zip(grids) {
        lay_out(&mut drafts, sheet, asked, &tiles, grid)?;
    }
    for name in &wanted.remove_pages {
        let page = drafts.page(name)?;
        drafts.edit(page, PageEdit::Remove)?;
        drafts.pages.remove(page);
    }
    // 重なりや、はみ出しは、ここでわかる。
    let new = config::parse(&drafts.text, context.folder).map_err(message)?;
    if goes_nowhere(&new) && !goes_nowhere(&config) {
        return Err(
            "「next_page」のボタンを置いた並びに、ページが1つしかありません。ページを足すか、ボタンをやめて\
             ください"
                .into(),
        );
    }
    Ok(drafts.text)
}

/// ページが1つしかない並びに、次のページへ進むボタンがあるか。
fn goes_nowhere(config: &Config) -> bool {
    let boards = BOARDS
        .into_iter()
        .filter_map(|board| config.pages_of(board));
    boards
        .filter(|pages| pages.last() == 0)
        .flat_map(|pages| pages.iter().flat_map(|page| &page.tiles))
        .any(|tile| match &tile.widget {
            Widget::Button(button) => button.action == Some(Action::NextPage),
            _ => false,
        })
}

/// `new` は、足すタイルのときの見分け方。
fn read_tile(
    tile: &WantedTile,
    new: Key,
    tiles: &mut Tiles,
    context: &Context,
) -> Result<Asked, String> {
    match (&tile.tile, &tile.kind) {
        (Some(name), None) => {
            let (page, index) = tiles.use_up(name)?;
            let kind = tiles.get(page, index).widget.kind();
            Ok(Asked {
                key: Key::Old(page, index),
                kind: None,
                fields: options::fields(kind, &tile.options, false, context.apps)?,
            })
        }
        (None, Some(kind)) => {
            let kind = options::kind(kind)?;
            Ok(Asked {
                key: new,
                kind: Some(kind),
                fields: options::fields(kind, &tile.options, true, context.apps)?,
            })
        }
        _ => Err(
            "tiles のそれぞれに、今あるタイルなら tile を、足すタイルなら kind を、どちらか1つだけ\
             書いてください"
                .into(),
        ),
    }
}

/// `wanted` が、並べ直すか消す、今あるページ。
fn touched(drafts: &Drafts, wanted: &Wanted) -> Result<Vec<usize>, String> {
    let mut names: Vec<&str> = Vec::new();
    let mut found = Vec::new();
    let listed = wanted.pages.iter().map(|page| &page.page);
    for name in listed.chain(&wanted.remove_pages) {
        if names.contains(&name.as_str()) {
            return Err(format!(
                "「{name}」が、pages と remove_pages の中に2回出てきます"
            ));
        }
        names.push(name);
        found.extend(drafts.find(name)?);
    }
    for name in &wanted.remove_pages {
        drafts.page(name)?;
    }
    Ok(found)
}

/// `wanted` のページに、`asked` のタイルを集める。場所は、まだ決めない。
fn gather(
    drafts: &mut Drafts,
    wanted: &WantedPage,
    asked: &[Asked],
    config: &Config,
) -> Result<Grid, String> {
    let page = drafts.page(&wanted.page)?;
    let grid = drafts.set_grid(page, wanted, config)?;
    for Asked { key, kind, fields } in asked {
        if let Some(kind) = kind {
            let add = PageEdit::Add(*kind, place([1, 1], [1, 1]), fields.clone());
            drafts.edit(page, add)?;
            drafts.pages[page].tiles.push(*key);
            continue;
        }
        if !fields.is_empty() {
            drafts.edit_tile(*key, TileEdit::Set(fields.clone()))?;
        }
        drafts.move_to(*key, page)?;
    }
    Ok(grid)
}

/// `wanted` のページに集めたタイルを、並べる。
fn lay_out(
    drafts: &mut Drafts,
    wanted: &WantedPage,
    asked: &[Asked],
    tiles: &Tiles,
    grid: Grid,
) -> Result<(), String> {
    let keys: Vec<_> = asked.iter().map(|asked| asked.key).collect();
    if wanted.arrange {
        let is_placed = |tile: &WantedTile| tile.pos.is_some() || tile.span.is_some();
        if wanted.tiles.iter().any(is_placed) {
            return Err(format!(
                "「{}」は arrange が true なので、pos と span は書けません。場所を決めるなら、arrange を\
                 外してください",
                wanted.page
            ));
        }
        let page = drafts.page(&wanted.page)?;
        return drafts.arrange(page, &keys, grid);
    }
    for (key, place) in keys.into_iter().zip(settle(wanted, asked, tiles, grid)?) {
        drafts.edit_tile(key, TileEdit::Place(place))?;
    }
    Ok(())
}

/// `wanted` のタイルの場所。書いてなければ、このページにあったタイルは動かさず、ほかは空いた所に置く。
fn settle(
    wanted: &WantedPage,
    asked: &[Asked],
    tiles: &Tiles,
    grid: Grid,
) -> Result<Vec<Place>, String> {
    // 頼まれた途中でページが増えるので、番号は、変える前のもので比べる。
    let page = tiles.find(&wanted.page);
    let filled = |place| Tile {
        place,
        colors: TileColors::default(),
        // 空きを探すだけなので、中身は何でもよい。
        widget: Widget::Volume,
    };
    let mut trial = Page {
        id: String::new(),
        grid,
        tiles: Vec::new(),
    };
    let mut wishes = Vec::new();
    for (tile, asked) in wanted.tiles.iter().zip(asked) {
        let old = match asked.key {
            Key::Old(page, index) => Some((page, tiles.get(page, index).place)),
            Key::New(..) => None,
        };
        let usual = asked.kind.map(|kind| items::about(kind).size.into());
        let span = old.map(|(_, place)| [place.width, place.height]).or(usual);
        let span = tile.span.or(span).unwrap_or([1, 1]);
        let stays = old.filter(|(from, _)| Some(*from) == page);
        let stays = stays.map(|(_, place)| [place.column, place.row]);
        let corner = tile.pos.or(stays);
        if let Some(corner) = corner {
            trial.tiles.push(filled(place(corner, span)));
        }
        wishes.push((corner, span));
    }
    let mut places = Vec::new();
    for (corner, span) in wishes {
        places.push(match corner {
            Some(corner) => place(corner, span),
            None => {
                let free = trial.vacancy(span[0], span[1]).ok_or_else(|| {
                    format!(
                        "「{}」に空きがありません。arrange を true にすると、全部のタイルを並べ直して、\
                         入りきらない分を次のページに移します",
                        wanted.page
                    )
                })?;
                trial.tiles.push(filled(free));
                free
            }
        });
    }
    Ok(places)
}

fn place([column, row]: [u8; 2], [width, height]: [u8; 2]) -> Place {
    Place {
        column,
        row,
        width,
        height,
    }
}
