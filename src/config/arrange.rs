//! ページとタイルの書き換え。

use std::{mem, ops::Range};

use toml_edit::{
    Array, ArrayOfTables, Document, InlineTable, Item, RawString, Table, TableLike, Value,
};

use super::{
    Action, ConfigError, Grid, Icon, KeyChord, Kind, Landing, Page, Pages, Place, Rgb,
    document::{
        Step, edit, find, find_mut, line_start, missing, number, remove, replace, set, tables,
        unreadable,
    },
};

/// ページの並び。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Board {
    Dock,
    Dashboard,
}

/// `board` の `page` 番目のページの書き換え。番号は、どれも 0 から数える。
#[derive(Debug, Clone, PartialEq)]
pub struct PageChange {
    pub board: Board,
    pub page: usize,
    pub edit: PageEdit,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PageEdit {
    /// この名前の空のページを、この番号に足す。
    Insert(String),
    Remove,
    /// 次のページと、順番を入れ替える。
    SwapWithNext,
    /// 名前を変える。このページへ切り替えるボタンの行き先も変える。
    Rename(String),
    Grid(Grid),
    /// タイルを足す。書かない項目は、省く。
    Add(Kind, Place, Fields),
    /// この番号のタイルを書き換える。
    Tile(usize, TileEdit),
    /// すべてのタイルを並べ直す。`places` は、番号の順の、ページと場所。ページは、このページを 0 とし、すぐ後ろに
    /// 足す `names` のページを 1 から数える。
    Arrange {
        places: Vec<(usize, Place)>,
        names: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum TileEdit {
    Place(Place),
    /// 大きさの同じ、この番号のタイルと、場所を入れ替える。
    SwapWith(usize),
    /// 同じ中身のタイルを、次の番号に足す。
    Copy(Place),
    Remove,
    /// このページの、最後のタイルにする。場所を渡さなければ、このあとで決める。
    MoveTo(Board, usize, Option<Place>),
    Set(Fields),
    /// 別の種類にする。場所、大きさ、色のほかの項目は消して、これを書く。
    Become(Kind, Fields),
}

/// 場所、大きさ、色のほかの、タイルの項目。
const OWN: [&str; 17] = [
    "label", "icon", "action", "show", "date", "seconds", "holidays", "events", "location",
    "artwork", "replies", "minutes", "path", "fit", "align", "every", "shuffle",
];

impl TileEdit {
    /// 1つの項目だけを書く。
    pub fn set(key: &'static str, setting: Option<Setting>) -> Self {
        Self::Set(vec![(key, setting)])
    }
}

impl Page {
    /// `tile` 番目のタイルを `place` に置く書き換え。今と同じ場所か、置けない場所なら `None`。
    pub fn put(&self, tile: usize, place: Place) -> Option<TileEdit> {
        match self.landing(tile, place) {
            _ if place == self.tiles[tile].place => None,
            Landing::Free => Some(TileEdit::Place(place)),
            Landing::Swap(other) => Some(TileEdit::SwapWith(other)),
            Landing::Blocked => None,
        }
    }
}

/// 書く項目と値。`None` なら、項目を消す。
pub type Fields = Vec<(&'static str, Option<Setting>)>;

/// タイルの項目の値。
#[derive(Debug, Clone, PartialEq)]
pub enum Setting {
    Switch(bool),
    Text(String),
    List(Vec<String>),
    /// 秒数。分数で書く。
    Minutes(u32),
    Numbers(Vec<u32>),
    Color(Rgb),
    /// `{ … }` の中の項目。
    Table(Fields),
}

impl Setting {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    fn value(&self) -> Value {
        match self {
            Self::Switch(on) => (*on).into(),
            Self::Text(text) => text.into(),
            Self::List(names) => Array::from_iter(names).into(),
            Self::Numbers(numbers) => {
                Array::from_iter(numbers.iter().copied().map(i64::from)).into()
            }
            Self::Minutes(seconds) => match seconds % 60 {
                0 => number(seconds / 60),
                _ => (f64::from(*seconds) / 60.).into(),
            },
            Self::Color(color) => color.to_string().into(),
            Self::Table(fields) => {
                let written = fields.iter().filter_map(|(key, setting)| {
                    let setting = setting.as_ref()?;
                    Some((*key, setting.value()))
                });
                InlineTable::from_iter(written).into()
            }
        }
    }
}

impl Icon {
    /// ボタンの `icon` に書く値。省いたのと同じなら `None`。
    pub fn setting(&self) -> Option<Setting> {
        let (glyph, file) = match self {
            Self::Target | Self::None => return None,
            Self::Glyph(glyph) => (Some(format!("{:04X}", u32::from(*glyph))), None),
            Self::File(path) => (None, Some(path.to_string_lossy())),
        };
        Some(Setting::Table(vec![
            ("glyph", glyph.map(Setting::Text)),
            ("file", file.map(Setting::text)),
        ]))
    }
}

impl Action {
    /// ボタンの `action` に書く値。`pages` は、ボタンのあるページの並び。
    pub fn setting(&self, pages: &Pages) -> Setting {
        let kind = match self {
            Self::Launch { .. } => "launch",
            Self::Keys(_) => "keys",
            Self::Page(_) => "page",
            Self::NextPage => "next_page",
            Self::Dashboard => "dashboard",
            Self::Settings => "settings",
        };
        let mut fields = vec![
            ("type", Some(Setting::text(kind))),
            ("path", None),
            ("args", None),
            ("keys", None),
            ("to", None),
        ];
        match self {
            Self::Launch { path, args } => {
                fields[1].1 = Some(Setting::text(path));
                fields[2].1 = (!args.is_empty()).then(|| Setting::List(args.clone()));
            }
            Self::Keys(chords) => {
                let keys = match chords.as_slice() {
                    [chord] => Setting::Text(chord.to_string()),
                    chords => Setting::List(chords.iter().map(KeyChord::to_string).collect()),
                };
                fields[3].1 = Some(keys);
            }
            Self::Page(page) => fields[4].1 = Some(Setting::text(&pages.get(*page).id)),
            Self::NextPage | Self::Dashboard | Self::Settings => {}
        }
        Setting::Table(fields)
    }
}

impl PageChange {
    /// `body` は、BOM を除いた中身。
    pub fn apply(&self, body: &str) -> Result<String, ConfigError> {
        let &Self { board, page, .. } = self;
        let path = |rest: &[Step]| [&path(board, page), rest].concat();
        let edit_page = |act: &dyn Fn(&mut Item) -> Result<(), ConfigError>| {
            edit(body, |root| act(find_mut(root, &path(&[]))?))
        };
        match &self.edit {
            PageEdit::Insert(id) => edit(body, |root| {
                pages(root, board)?.insert(page, Table::from_iter([("id", id)]))
            }),
            PageEdit::Remove => remove_table(body, &path(&[])),
            PageEdit::SwapWithNext => edit(body, |root| pages(root, board)?.swap_with_next(page)),
            PageEdit::Rename(id) => edit(body, |root| pages(root, board)?.rename(page, id)),
            PageEdit::Grid(grid) => edit_page(&|page| set_grid(page, *grid)),
            PageEdit::Arrange { places, names } => edit(body, |root| {
                let own = find_mut(root, &path(&[]))?;
                let grid = own.get("grid").cloned();
                let moved = Tables::of(own, "tiles")?.arrange(places, names.len())?;
                for (index, (name, tiles)) in names.iter().zip(moved).enumerate() {
                    let mut new = Table::from_iter([("id", name)]);
                    new.extend(grid.iter().map(|grid| ("grid", grid.clone())));
                    new.insert("tiles", ArrayOfTables::from_iter(tiles).into());
                    pages(root, board)?.insert(page + 1 + index, new)?;
                }
                Ok(())
            }),
            PageEdit::Add(kind, place, fields) => edit_page(&|page| {
                let mut tile = Table::from_iter([("widget", kind.name())]);
                set_place(&mut tile, *place);
                for (key, setting) in fields {
                    if let Some(setting) = setting {
                        tile.insert(key, setting.value().into());
                    }
                }
                let mut tiles = Tables::of(page, "tiles")?;
                tiles.insert(tiles.len(), tile)
            }),
            &PageEdit::Tile(tile, ref change) => {
                let edit_tile = |act: &dyn Fn(&mut Tables) -> Result<(), ConfigError>| {
                    edit_page(&|page| act(&mut Tables::of(page, "tiles")?))
                };
                let path = path(&[Step::Key("tiles"), Step::Index(tile)]);
                match change {
                    TileEdit::Place(place) => edit_tile(&|tiles| {
                        set_place(tiles.get_mut(tile)?, *place);
                        Ok(())
                    }),
                    &TileEdit::SwapWith(other) => {
                        edit_tile(&|tiles| tiles.swap_places(tile, other))
                    }
                    TileEdit::Copy(place) => edit_tile(&|tiles| {
                        let mut copy = tiles.copy(tile)?;
                        set_place(&mut copy, *place);
                        tiles.insert(tile + 1, copy)
                    }),
                    TileEdit::Remove => remove_table(body, &path),
                    &TileEdit::MoveTo(board, page, place) => edit(body, |root| {
                        let from = self::path(self.board, self.page);
                        let mut moved = Tables::of(find_mut(root, &from)?, "tiles")?.take(tile)?;
                        if let Some(place) = place {
                            set_place(&mut moved, place);
                        }
                        let to = find_mut(root, &self::path(board, page))?;
                        let mut tiles = Tables::of(to, "tiles")?;
                        tiles.insert(tiles.len(), moved)
                    }),
                    TileEdit::Set(fields) => write(body, &path, fields),
                    TileEdit::Become(kind, fields) => {
                        let is_unused = |key: &&str| fields.iter().all(|(used, _)| used != key);
                        let unused = OWN.into_iter().filter(is_unused);
                        let widget = ("widget", Some(Setting::text(kind.name())));
                        let fields = [widget]
                            .into_iter()
                            .chain(unused.map(|key| (key, None)))
                            .chain(fields.iter().cloned());
                        write(body, &path, &fields.collect())
                    }
                }
            }
        }
    }
}

/// `page` 番目のページの場所。
fn path(board: Board, page: usize) -> Vec<Step> {
    let mut path = match board {
        Board::Dock => vec![Step::Key("pages")],
        Board::Dashboard => vec![Step::Key("dashboard"), Step::Key("pages")],
    };
    path.push(Step::Index(page));
    path
}

/// `board` のページ。ダッシュボードの表がなければ、足す。
fn pages(root: &mut Item, board: Board) -> Result<Tables<'_>, ConfigError> {
    let parent = match board {
        Board::Dock => root,
        Board::Dashboard => {
            let root = root.as_table_mut().ok_or_else(missing)?;
            root.entry("dashboard").or_insert_with(|| {
                let mut dashboard = Table::new();
                // [dashboard] の行は書かず、[[dashboard.pages]] だけを書く。
                dashboard.set_implicit(true);
                dashboard.into()
            })
        }
    };
    Tables::of(parent, "pages")
}

/// 表の並び。書き方によって、足し方が違う。
enum Tables<'a> {
    /// `[[key]]`
    Headed(&'a mut ArrayOfTables),
    /// `key = [{ … }]`
    Inline(&'a mut Array),
}

impl<'a> Tables<'a> {
    /// `parent` の `key`。なければ、`parent` と同じ書き方で足す。
    fn of(parent: &'a mut Item, key: &str) -> Result<Self, ConfigError> {
        let empty = match parent.is_inline_table() {
            true => Item::Value(Array::new().into()),
            false => ArrayOfTables::new().into(),
        };
        let parent = parent.as_table_like_mut().ok_or_else(missing)?;
        match parent.entry(key).or_insert(empty) {
            Item::ArrayOfTables(tables) => Ok(Self::Headed(tables)),
            Item::Value(Value::Array(tables)) => Ok(Self::Inline(tables)),
            _ => Err(missing()),
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::Headed(tables) => tables.len(),
            Self::Inline(tables) => tables.len(),
        }
    }

    fn get_mut(&mut self, index: usize) -> Result<&mut dyn TableLike, ConfigError> {
        let table: Option<&mut dyn TableLike> = match self {
            Self::Headed(tables) => tables.get_mut(index).map(|table| table as _),
            Self::Inline(tables) => tables
                .get_mut(index)
                .and_then(Value::as_inline_table_mut)
                .map(|table| table as _),
        };
        table.ok_or_else(missing)
    }

    /// 前の表のすぐ後ろに書く。
    fn insert(&mut self, index: usize, mut table: Table) -> Result<(), ConfigError> {
        if index > self.len() {
            return Err(missing());
        }
        match self {
            Self::Headed(tables) => {
                let decor = table.decor_mut();
                if decor.prefix().is_none() {
                    decor.set_prefix("\n");
                }
                // 位置がなければ、前の表に続く。
                each_header(&mut table, &mut |table| table.set_position(None));
                tables.insert(index, table);
            }
            Self::Inline(tables) => tables.insert(index, table.into_inline_table()),
        }
        Ok(())
    }

    /// `index` の表の写し。上のコメントは、元の表だけに残す。
    fn copy(&self, index: usize) -> Result<Table, ConfigError> {
        let copy = match self {
            Self::Headed(tables) => tables.get(index).cloned().map(|mut table| {
                let prefix = table.decor().prefix().and_then(RawString::as_str);
                let indent = prefix.unwrap_or_default().rsplit('\n').next();
                let prefix = format!("\n{}", indent.unwrap_or_default());
                table.decor_mut().set_prefix(prefix);
                table
            }),
            Self::Inline(tables) => tables
                .get(index)
                .and_then(Value::as_inline_table)
                .cloned()
                .map(InlineTable::into_table),
        };
        copy.ok_or_else(missing)
    }

    /// タイルを `places` に置き、次からの `added` ページに移すものを、ページごとに抜き出す。
    fn arrange(
        &mut self,
        places: &[(usize, Place)],
        added: usize,
    ) -> Result<Vec<Vec<Table>>, ConfigError> {
        if places.len() != self.len() {
            return Err(missing());
        }
        for (tile, (_, place)) in places.iter().enumerate() {
            set_place(self.get_mut(tile)?, *place);
        }
        let mut moved = vec![Vec::new(); added];
        // 抜き出しても、残りの番号が変わらないように、後ろから見る。
        for (tile, &(page, _)) in places.iter().enumerate().rev() {
            if let Some(page) = page.checked_sub(1) {
                let tiles: &mut Vec<_> = moved.get_mut(page).ok_or_else(missing)?;
                tiles.insert(0, self.take(tile)?);
            }
        }
        Ok(moved)
    }

    /// 上のコメントも、一緒に抜き出す。
    fn take(&mut self, index: usize) -> Result<Table, ConfigError> {
        let taken = match self {
            Self::Headed(tables) => {
                let table = tables.get(index).cloned();
                tables.remove(index);
                table
            }
            Self::Inline(tables) => match tables.remove(index) {
                Value::InlineTable(table) => Some(table.into_table()),
                _ => None,
            },
        };
        taken.ok_or_else(missing)
    }

    /// 上のコメントも、表と一緒に動く。
    fn swap_with_next(&mut self, index: usize) -> Result<(), ConfigError> {
        let next = index + 1;
        if next >= self.len() {
            return Err(missing());
        }
        match self {
            Self::Headed(tables) => {
                // 書く順は、並びの順ではなく、表の位置で決まる。使っていた位置を、上から順に渡す。
                let mut positions = Vec::new();
                for table in [index, next] {
                    let table = tables.get_mut(table).ok_or_else(missing)?;
                    each_header(table, &mut |table| positions.push(table.position()));
                }
                positions.sort_unstable();
                let mut positions = positions.into_iter();
                let moved = tables.remove(next);
                tables.insert(index, moved);
                for table in [index, next] {
                    let table = tables.get_mut(table).ok_or_else(missing)?;
                    each_header(table, &mut |table| {
                        table.set_position(positions.next().flatten());
                    });
                }
            }
            Self::Inline(tables) => {
                let mut moved = tables.remove(next);
                let first = tables.get_mut(index).ok_or_else(missing)?;
                mem::swap(first.decor_mut(), moved.decor_mut());
                tables.insert_formatted(index, moved);
            }
        }
        Ok(())
    }

    /// 2枚のタイルの `pos` を入れ替える。
    fn swap_places(&mut self, a: usize, b: usize) -> Result<(), ConfigError> {
        let mut corner = |tile| corner(self.get_mut(tile)?).ok_or_else(missing);
        let (first, second) = (corner(a)?, corner(b)?);
        set_pair(self.get_mut(a)?, "pos", second);
        set_pair(self.get_mut(b)?, "pos", first);
        Ok(())
    }

    /// `index` のページの名前を変え、行き先にしているボタンも、それに合わせる。
    fn rename(&mut self, index: usize, id: &str) -> Result<(), ConfigError> {
        let page = self.get_mut(index)?;
        let old = page.get("id").and_then(Item::as_str).ok_or_else(missing)?;
        let old = old.to_owned();
        set(page, "id", id);
        for page in 0..self.len() {
            for tile in tables(self.get_mut(page)?.get_mut("tiles")) {
                let action = tile.get_mut("action").and_then(Item::as_table_like_mut);
                let is = |action: &dyn TableLike, key, value: &str| {
                    action.get(key).and_then(Item::as_str) == Some(value)
                };
                if let Some(action) = action
                    && is(action, "type", "page")
                    && is(action, "to", &old)
                {
                    set(action, "to", id);
                }
            }
        }
        Ok(())
    }
}

/// `table` と、その中の、見出しのある表のすべてに `act` を行う。
fn each_header(table: &mut Table, act: &mut dyn FnMut(&mut Table)) {
    // 見出しのない親の表には、位置がない。
    if table.position().is_some() {
        act(table);
    }
    for (_, item) in table.iter_mut() {
        match item {
            Item::Table(table) => each_header(table, act),
            Item::ArrayOfTables(tables) => {
                tables.iter_mut().for_each(|table| each_header(table, act));
            }
            _ => {}
        }
    }
}

fn corner(tile: &dyn TableLike) -> Option<[u8; 2]> {
    let mut pair = tile.get("pos")?.as_array()?.iter().map(Value::as_integer);
    let mut side = || u8::try_from(pair.next()??).ok();
    Some([side()?, side()?])
}

fn set_place(tile: &mut dyn TableLike, place: Place) {
    set_pair(tile, "pos", [place.column, place.row]);
    let span = [place.width, place.height];
    // 省いてあれば、1×1 のままにする。
    if span != [1, 1] || tile.contains_key("span") {
        set_pair(tile, "span", span);
    }
}

/// 2つの数の配列を書く。変わらない数と、その前後のコメントは、そのまま残す。
fn set_pair(tile: &mut dyn TableLike, key: &str, pair: [u8; 2]) {
    let old = tile.get_mut(key).and_then(Item::as_array_mut);
    if let Some(old) = old.filter(|old| old.len() == pair.len()) {
        for (old, new) in old.iter_mut().zip(pair) {
            if old.as_integer() != Some(new.into()) {
                replace(old, number(new));
            }
        }
    } else {
        set(tile, key, pair.into_iter().map(number).collect::<Array>());
    }
}

fn set_grid(page: &mut Item, grid: Grid) -> Result<(), ConfigError> {
    let page = page.as_table_like_mut().ok_or_else(missing)?;
    let sides = [("columns", grid.columns), ("rows", grid.rows)];
    if let Some(old) = page.get_mut("grid").and_then(Item::as_table_like_mut) {
        for (key, count) in sides {
            set(old, key, number(count));
        }
    } else {
        let sides = sides.map(|(key, count)| (key, number(count)));
        set(page, "grid", InlineTable::from_iter(sides));
    }
    Ok(())
}

/// `path` の表に、`fields` を書く。
fn write(text: &str, path: &[Step], fields: &Fields) -> Result<String, ConfigError> {
    let mut edited = text.to_owned();
    for (key, setting) in fields {
        let field = [path, &[Step::Key(key)]].concat();
        let document = Document::parse(edited.as_str()).map_err(unreadable)?;
        let old = find(document.as_item(), &field);
        edited = match (old, setting) {
            (None, None) => continue,
            (Some(old), None) => remove_field(&edited, path, key, old)?,
            (Some(old), Some(Setting::Table(fields))) if old.is_table_like() => {
                write(&edited, &field, fields)?
            }
            (_, Some(setting)) => edit(&edited, |root| {
                let table = find_mut(root, path)?.as_table_like_mut();
                write_setting(table.ok_or_else(missing)?, key, setting);
                Ok(())
            })?,
        };
    }
    tidy(text, &edited, path)
}

/// 1行に書いた表の項目が増えるか減るかしたら、空白をそろえる。
fn tidy(before: &str, after: &str, path: &[Step]) -> Result<String, ConfigError> {
    let keys = |text: &str| {
        let document = Document::parse(text).map_err(unreadable)?;
        let table = find(document.as_item(), path).and_then(Item::as_inline_table);
        Ok(table.map(|table| {
            table
                .iter()
                .map(|(key, _)| key.to_owned())
                .collect::<Vec<_>>()
        }))
    };
    if keys(before)? == keys(after)? {
        return Ok(after.to_owned());
    }
    edit(after, |root| {
        let table = find_mut(root, path)?.as_inline_table_mut();
        // 何行かに分けてあれば、コメントもあるかもしれない。
        if let Some(table) = table.filter(|table| !table.to_string().contains('\n')) {
            table.fmt();
        }
        Ok(())
    })
}

/// `path` の表の `key` を消す。`old` は、いま書いてあるもの。
fn remove_field(
    text: &str,
    path: &[Step],
    key: &'static str,
    old: &Item,
) -> Result<String, ConfigError> {
    let field = [path, &[Step::Key(key)]].concat();
    match old {
        // `key.name = …` の行が、項目の数だけある。
        Item::Table(table) if table.is_dotted() => {
            table.iter().try_fold(text.to_owned(), |text, (name, _)| {
                remove(&text, &field, name)
            })
        }
        Item::Table(_) => remove_table(text, &field),
        _ => remove(text, path, key),
    }
}

fn write_setting(tile: &mut dyn TableLike, key: &str, setting: &Setting) {
    match (setting, tile.get_mut(key).and_then(Item::as_array_mut)) {
        (Setting::List(names), Some(old)) => set_list(old, names.iter().map(Value::from)),
        (Setting::Numbers(numbers), Some(old)) => {
            set_list(old, numbers.iter().copied().map(i64::from).map(Value::from));
        }
        _ => set(tile, key, setting.value()),
    }
}

/// 空白とコメントは、場所に付いたまま残す。
fn set_list(old: &mut Array, new: impl ExactSizeIterator<Item = Value>) {
    while old.len() > new.len() {
        let removed = old.remove(old.len() - 1);
        let above = removed.decor().prefix().and_then(RawString::as_str);
        let above = above.filter(|above| above.contains('#'));
        if let Some((comment, _)) = above.and_then(|above| above.rsplit_once('\n')) {
            let rest = old.trailing().as_str().unwrap_or_default();
            let rest = rest.strip_prefix('\n').unwrap_or(rest);
            old.set_trailing(format!("{comment}\n{rest}"));
        }
    }
    let mut new = new;
    for (old, value) in old.iter_mut().zip(&mut new) {
        replace(old, value);
    }
    // 1行に1つずつ書いてあれば、足すものも、同じように書く。
    let prefix = old
        .iter()
        .last()
        .and_then(|last| last.decor().prefix()?.as_str());
    let indent = prefix.and_then(|prefix| Some(format!("\n{}", prefix.rsplit_once('\n')?.1)));
    for mut value in new {
        value
            .decor_mut()
            .set_prefix(indent.as_deref().unwrap_or(" "));
        old.push_formatted(value);
    }
}

/// `path` の表を消す。中の表も消える。上に書いたコメントは、続く所に残す。
pub(super) fn remove_table(text: &str, path: &[Step]) -> Result<String, ConfigError> {
    let document = Document::parse(text).map_err(unreadable)?;
    let table = find(document.as_item(), path).ok_or_else(missing)?;
    if let (true, Some((Step::Index(index), list))) = (table.is_inline_table(), path.split_last()) {
        return edit(text, |root| {
            let list = find_mut(root, list)?.as_array_mut();
            list.ok_or_else(missing)?.remove(*index);
            Ok(())
        });
    }
    let mut blocks = Vec::new();
    find_blocks(
        document.as_table(),
        table.span().as_ref(),
        false,
        &mut blocks,
    );
    blocks.sort_by_key(|block| block.start);
    let mut end = document
        .trailing()
        .span()
        .map_or(text.len(), |trailing| trailing.start);
    let mut text = text.to_owned();
    // 前から消すと、後ろの場所が変わる。
    for block in blocks.into_iter().rev() {
        if block.is_removed {
            let start = match text[block.start..block.header].contains('#') {
                true => line_start(&text, block.header),
                false => block.start,
            };
            text.replace_range(start..end, "");
        }
        end = block.start;
    }
    Ok(text)
}

/// 見出しのある表の、書いてある所。次の表の `start` まで続く。
struct Block {
    /// 前の表の中身が終わった所。見出しの上の空行とコメントを含む。
    start: usize,
    header: usize,
    is_removed: bool,
}

/// `table` と、その中の表を `blocks` に加える。見出しが `removed` にある表と、その中の表を消す。
fn find_blocks(
    table: &Table,
    removed: Option<&Range<usize>>,
    is_inside: bool,
    blocks: &mut Vec<Block>,
) {
    // 見出しのない親の表にも、範囲はある。
    let header = table.position().and(table.span());
    let is_removed = is_inside || (header.is_some() && header.as_ref() == removed);
    if let Some(header) = header {
        let above = table.decor().prefix().and_then(RawString::span);
        blocks.push(Block {
            start: above.map_or(header.start, |above| above.start),
            header: header.start,
            is_removed,
        });
    }
    for (_, item) in table.iter() {
        match item {
            Item::Table(table) => find_blocks(table, removed, is_removed, blocks),
            Item::ArrayOfTables(tables) => {
                for table in tables {
                    find_blocks(table, removed, is_removed, blocks);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::{
        super::change::tests::{BUSY, changed_lines, edited, read},
        PageEdit::{Add, Insert, Remove, Rename, SwapWithNext, Tile},
        *,
    };
    use crate::config::{Action, Change, Config, EXAMPLE, Page, Pages, Widget, schema};

    /// 見出しで書いた中の表と、間に挟まった別の表と、行ごとのコメントのある設定。
    pub const NOTED: &str = "\
version = 1

# 1枚目のページ
[[pages]] # 見出し
id = \"a\" # 名前

# 起動
  [[pages.tiles]]
  widget = \"button\"
  pos = [1, 1]
  label = \"A\"
  # 行き先
  [pages.tiles.action]
  type = \"page\" # 種類
  to = \"b\" # b へ

# 見た目
[look]
gap = 8

# 資源
[[pages.tiles]]
widget = \"system\"
pos = [2, 1]
span = [3, 2]
show = [
  # 先頭
  \"cpu\",
  \"gpu\", # 絵を描く
  \"disk:D\",
]

[[dashboard.pages]]
id = \"b\"

# 2枚目のページ
[[pages]]
id = \"b\"
grid = { columns = 6, rows = 1 } # 1行だけ
# 戻る
[[pages.tiles]]
widget = \"button\"
pos = [1, 1]
label = \"B\"
action = { type = \"page\", to = \"a\" }
# おわり";

    fn at([column, row, width, height]: [u8; 4]) -> Place {
        Place {
            column,
            row,
            width,
            height,
        }
    }

    fn on(board: Board, page: usize, edit: PageEdit) -> Change {
        Change::Page(PageChange { board, page, edit })
    }

    fn dock(page: usize, edit: PageEdit) -> Change {
        on(Board::Dock, page, edit)
    }

    fn board(edit: PageEdit) -> Change {
        on(Board::Dashboard, 0, edit)
    }

    fn set(tile: usize, fields: Fields) -> PageEdit {
        Tile(tile, TileEdit::Set(fields))
    }

    fn label(label: &str) -> (&'static str, Option<Setting>) {
        ("label", Some(Setting::text(label)))
    }

    fn icon(icon: Icon) -> (&'static str, Option<Setting>) {
        ("icon", icon.setting())
    }

    /// `text` のドックのボタンの `action`。
    fn action(text: &str, action: &Action) -> (&'static str, Option<Setting>) {
        ("action", Some(action.setting(&read(text).pages)))
    }

    fn launch(path: &str, args: &[&str]) -> Action {
        Action::Launch {
            path: path.into(),
            args: args.iter().copied().map(String::from).collect(),
        }
    }

    /// `chords` は、空白で区切る。
    fn keys(chords: &str) -> Action {
        let chords = chords.split(' ').map(|chord| chord.parse().unwrap());
        Action::Keys(chords.collect())
    }

    /// `text` のドックの、最初から数えて `page` 番目のページへ変えるボタン。
    fn turn(text: &str, page: usize) -> Action {
        Action::Page(read(text).pages.id(page))
    }

    fn list(names: &[&str]) -> Option<Setting> {
        Some(Setting::List(
            names.iter().copied().map(String::from).collect(),
        ))
    }

    /// それぞれの設定に当てられる、すべての種類の書き換え。
    pub fn every_edit() -> Vec<(&'static str, Change)> {
        let example = [
            dock(0, Tile(0, TileEdit::Place(at([6, 1, 1, 2])))),
            dock(0, Tile(3, TileEdit::Place(at([6, 1, 2, 2])))),
            dock(0, Tile(0, TileEdit::SwapWith(2))),
            dock(0, Tile(6, TileEdit::Copy(at([6, 1, 2, 2])))),
            dock(0, Tile(0, TileEdit::Remove)),
            dock(0, Tile(6, TileEdit::Remove)),
            dock(0, Add(Kind::Clock, at([6, 1, 2, 2]), vec![])),
            dock(
                0,
                Add(
                    Kind::Button,
                    at([6, 1, 1, 2]),
                    vec![
                        label("絵"),
                        action(EXAMPLE, &launch("shell:AppsFolder\\a!b", &[])),
                    ],
                ),
            ),
            dock(0, Tile(0, TileEdit::Become(Kind::Clock, vec![]))),
            dock(0, set(0, vec![label("")])),
            dock(0, set(0, vec![icon(Icon::Glyph('\u{E714}'))])),
            dock(0, set(3, vec![icon(Icon::File("C:\\絵 '1'.png".into()))])),
            dock(0, set(3, vec![icon(Icon::None)])),
            dock(0, set(0, vec![action(EXAMPLE, &keys("Ctrl+Shift+M"))])),
            dock(0, set(3, vec![action(EXAMPLE, &launch("C:\\a b", &["1"]))])),
            dock(0, set(3, vec![action(EXAMPLE, &turn(EXAMPLE, 1))])),
            dock(0, set(3, vec![action(EXAMPLE, &Action::NextPage)])),
            dock(0, set(3, vec![action(EXAMPLE, &Action::Dashboard)])),
            dock(0, set(3, vec![action(EXAMPLE, &Action::Settings)])),
            dock(0, set(3, vec![action(EXAMPLE, &keys("Ctrl+K Ctrl+K S"))])),
            dock(0, set(3, vec![("action", None)])),
            dock(1, Insert("空".into())),
            dock(2, Insert("空".into())),
            dock(0, SwapWithNext),
            dock(0, Rename("first \"1\"".into())),
            dock(1, Rename("曲".into())),
            dock(
                1,
                PageEdit::Grid(Grid {
                    columns: 8,
                    rows: 2,
                }),
            ),
            dock(
                0,
                PageEdit::Grid(Grid {
                    columns: 24,
                    rows: 2,
                }),
            ),
            board(Tile(2, TileEdit::set("show", list(&["network", "cpu"])))),
            board(Tile(2, TileEdit::Remove)),
            board(Tile(9, TileEdit::Remove)),
            on(Board::Dashboard, 1, Insert("2".into())),
            dock(0, spread(EXAMPLE, Board::Dock, 0, 1)),
            dock(0, spread(EXAMPLE, Board::Dock, 0, 2)),
            dock(1, spread(EXAMPLE, Board::Dock, 1, 1)),
            board(spread(EXAMPLE, Board::Dashboard, 0, 1)),
        ];
        let busy = [
            dock(0, Tile(0, TileEdit::Place(at([2, 1, 3, 2])))),
            dock(0, Tile(0, TileEdit::Copy(at([1, 1, 8, 1])))),
            dock(0, Tile(0, TileEdit::Remove)),
            dock(0, Add(Kind::Calendar, at([1, 1, 1, 1]), vec![])),
            dock(0, Insert("先頭".into())),
            dock(1, Insert("空".into())),
            dock(0, Rename("主".into())),
            dock(
                0,
                PageEdit::Grid(Grid {
                    columns: 9,
                    rows: 2,
                }),
            ),
            board(Tile(0, TileEdit::Remove)),
            board(Add(Kind::Media, at([1, 1, 1, 1]), vec![])),
            on(Board::Dashboard, 1, Insert("2".into())),
            board(Remove),
            dock(0, spread(BUSY, Board::Dock, 0, 1)),
        ];
        let noted = [
            dock(0, Tile(0, TileEdit::Copy(at([1, 2, 1, 1])))),
            dock(0, Tile(0, TileEdit::Remove)),
            dock(0, Tile(1, TileEdit::Remove)),
            dock(0, set(0, vec![label("甲"), icon(Icon::Glyph('\u{E714}'))])),
            dock(
                0,
                set(0, vec![action(NOTED, &launch("C:\\a", &["b", "c"]))]),
            ),
            dock(0, set(0, vec![action(NOTED, &keys("F9"))])),
            dock(0, set(0, vec![action(NOTED, &Action::Dashboard)])),
            dock(0, set(0, vec![("action", None)])),
            dock(1, set(0, vec![("action", None)])),
            dock(0, Tile(1, TileEdit::set("show", list(&["gpu"])))),
            dock(0, Tile(1, TileEdit::set("show", None))),
            dock(
                0,
                Tile(1, TileEdit::Become(Kind::Button, vec![label("甲")])),
            ),
            dock(0, SwapWithNext),
            dock(0, Rename("c".into())),
            dock(1, Rename("c".into())),
            dock(1, Tile(0, TileEdit::Remove)),
            dock(2, Insert("c".into())),
            board(Add(Kind::Media, at([1, 1, 1, 1]), vec![])),
            dock(0, spread(NOTED, Board::Dock, 0, 1)),
        ];
        let with = |text| move |change| (text, change);
        example
            .into_iter()
            .map(with(EXAMPLE))
            .chain(busy.into_iter().map(with(BUSY)))
            .chain(noted.into_iter().map(with(NOTED)))
            .collect()
    }

    /// `page` 番目のページのタイルを、左上から1マスずつ並べ直し、`added` 枚を、1枚ずつ新しいページへ移す。
    fn spread(text: &str, board: Board, page: usize, added: usize) -> PageEdit {
        let config = read(text);
        let pages = config.pages_of(board).unwrap();
        let page = pages.get(pages.id(page));
        let count = page.tiles.len();
        let place = |tile: usize| {
            let (columns, tile) = (usize::from(page.grid.columns), tile);
            at([(tile % columns) as u8 + 1, (tile / columns) as u8 + 1, 1, 1])
        };
        PageEdit::Arrange {
            places: (0..count)
                .map(|tile| match (tile + added).checked_sub(count) {
                    // 先頭の1枚は、残す。
                    Some(moved) if tile > 0 => (moved + 1, at([1, 1, 1, 1])),
                    _ => (0, place(tile)),
                })
                .collect(),
            names: (0..added).map(|index| format!("移した{index}")).collect(),
        }
    }

    /// `config` のページごとの、名前、列と行、タイル。ボタンの行き先は、番号ではなく名前にする。
    fn contents(pages: &Pages) -> Vec<(String, Grid, Vec<String>)> {
        let tile = |tile: &crate::config::Tile| {
            let target = match &tile.widget {
                Widget::Button(button) => match button.action {
                    Some(Action::Page(id)) => pages.get(id).id.as_str(),
                    _ => "",
                },
                _ => "",
            };
            // 番号だけを消す。
            let widget = format!("{:?}", tile.widget);
            let widget = match widget.split_once("PageId(") {
                Some((before, _)) => before.to_owned(),
                None => widget,
            };
            format!("{:?} {widget} -> {target}", tile.place)
        };
        let page = |page: &Page| {
            let tiles = page.tiles.iter().map(tile).collect();
            (page.id.clone(), page.grid, tiles)
        };
        (0..=pages.last())
            .map(|index| page(pages.get(pages.id(index))))
            .collect()
    }

    fn comments(text: &str) -> Vec<&str> {
        let whole = |line: &&str| line.trim_start().starts_with('#');
        text.lines().filter(whole).collect()
    }

    #[test]
    fn every_edit_gives_a_valid_file_and_keeps_the_comments_and_the_other_parts() {
        for (text, change) in every_edit() {
            let after = edited(text, change.clone());
            let (old, new) = (read(text), read(&after));
            assert_ne!(old, new, "{change:?}");
            // 書き換えたのと別の並びと、ページのほかの設定は変わらない。
            let Change::Page(PageChange { board, .. }) = change else {
                panic!("{change:?}");
            };
            let other = |config: &Config| match board {
                Board::Dock => format!("{:?}", config.dashboard),
                Board::Dashboard => format!("{:?}", config.pages),
            };
            assert_eq!(other(&old), other(&new), "{change:?}");
            assert_eq!((old.look, &old.dock), (new.look, &new.dock), "{change:?}");

            let kept = comments(&after);
            for comment in comments(text) {
                // 配列や表の中のコメントは、表と一緒に消える。
                let is_inside = ["  # 行き先", "  # 先頭"].contains(&comment);
                assert!(
                    is_inside || kept.contains(&comment),
                    "{change:?}: {comment}"
                );
            }
        }
    }

    #[test]
    fn arranged_tiles_keep_their_contents_wherever_they_go() {
        for (text, change) in every_edit() {
            let Change::Page(PageChange {
                board,
                page,
                edit: PageEdit::Arrange { places, names },
            }) = &change
            else {
                continue;
            };
            let widgets = |config: &Config, from: usize, count: usize| {
                let pages = config.pages_of(*board).unwrap();
                let pages = (from..from + count).map(|index| pages.get(pages.id(index)));
                let mut found = Vec::new();
                for (index, page) in pages.enumerate() {
                    for tile in &page.tiles {
                        // 番号は、ページを足すと変わる。
                        let widget = format!("{:?}", tile.widget);
                        let widget = widget.split("PageId(").next().unwrap().to_owned();
                        found.push((index, tile.place, page.grid, widget));
                    }
                }
                found
            };
            let (old, new) = (read(text), read(&edited(text, change.clone())));
            let mut expected: Vec<_> = widgets(&old, *page, 1)
                .into_iter()
                .zip(places)
                .map(|((_, _, grid, widget), (to, place))| (*to, *place, grid, widget))
                .collect();
            expected.sort_by_key(|(to, ..)| *to);
            assert_eq!(
                widgets(&new, *page, names.len() + 1),
                expected,
                "{change:?}"
            );
            let old_last = old.pages_of(*board).unwrap().last();
            assert_eq!(new.pages_of(*board).unwrap().last(), old_last + names.len());
        }
    }

    #[test]
    fn tile_moved_to_another_page_takes_everything_along() {
        for (text, from, (board, to)) in [
            (EXAMPLE, 0, (Board::Dock, 1)),
            (EXAMPLE, 1, (Board::Dock, 0)),
            (EXAMPLE, 0, (Board::Dashboard, 0)),
            (BUSY, 0, (Board::Dashboard, 0)),
            (NOTED, 0, (Board::Dashboard, 0)),
        ] {
            let old = read(text);
            let count = |config: &Config, board, page| {
                let pages = config.pages_of(board).unwrap();
                pages.get(pages.id(page)).tiles.len()
            };
            let last = count(&old, board, to);
            let moved = edited(text, dock(from, Tile(0, TileEdit::MoveTo(board, to, None))));
            // 置いたあとで、空いている所へ動かす。
            let grid = Grid {
                columns: 24,
                rows: 24,
            };
            let moved = edited(&moved, on(board, to, PageEdit::Grid(grid)));
            let place = at([20, 24, 1, 1]);
            let placed = Tile(last, TileEdit::Place(place));
            let moved = edited(&moved, on(board, to, placed));
            let widgets = |text: &str, board| {
                crate::config::widgets(text, std::path::Path::new(r"C:\"), board).unwrap()
            };
            let tile = &widgets(text, Board::Dock)[from][0];
            let new = widgets(&moved, board);
            assert_eq!(new[to].len(), last + 1);
            assert_eq!(new[to][last].kind(), tile.kind(), "いちばん後ろ");
            for comment in comments(text) {
                assert!(
                    comments(&moved).contains(&comment) || comment.starts_with("  # "),
                    "{comment}"
                );
            }
        }
    }

    #[test]
    fn tile_moved_to_a_place_changes_nothing_but_the_place() {
        // どちらも、行き先に空きがある。
        for (from, (board, to), place) in [
            ((Board::Dock, 0), (Board::Dock, 1), [5, 1, 1, 1]),
            ((Board::Dock, 1), (Board::Dock, 0), [6, 1, 1, 2]),
            ((Board::Dashboard, 0), (Board::Dock, 0), [6, 1, 2, 2]),
        ] {
            let page = |config: &Config, (board, page)| {
                let pages = config.pages_of(board).unwrap().clone();
                (pages.id(page), pages)
            };
            let change = Tile(0, TileEdit::MoveTo(board, to, Some(at(place))));
            let after = read(&edited(EXAMPLE, on(from.0, from.1, change)));
            let (id, pages) = page(&read(EXAMPLE), from);
            let old = &pages.get(id).tiles[0];
            let (id, pages) = page(&after, (board, to));
            let new = pages.get(id).tiles.last().unwrap();
            assert_eq!(new.place, at(place));
            assert_eq!((&new.widget, new.colors), (&old.widget, old.colors));
        }
    }

    #[test]
    fn newlines_and_the_bom_stay() {
        for (text, change) in every_edit() {
            let crlf = format!("\u{feff}{}", text.replace('\n', "\r\n"));
            let expected = edited(text, change.clone()).replace('\n', "\r\n");
            let after = edited(&crlf, change.clone());
            assert_eq!(after, format!("\u{feff}{expected}"), "{change:?}");
        }
    }

    #[test]
    fn only_the_lines_of_the_edited_values_change() {
        const POS: &str = "                        # 列、行。左上が [1, 1]\n";
        for (change, expected) in [
            (
                dock(0, Tile(0, TileEdit::Place(at([6, 1, 1, 2])))),
                vec![(format!("pos = [1, 1]{POS}"), format!("pos = [6, 1]{POS}"))],
            ),
            (
                dock(0, Tile(6, TileEdit::Place(at([7, 1, 6, 2])))),
                vec![
                    ("pos = [8, 1]\n".into(), "pos = [7, 1]\n".into()),
                    ("span = [5, 2]\n".into(), "span = [6, 2]\n".into()),
                ],
            ),
            (
                dock(0, Tile(0, TileEdit::SwapWith(2))),
                vec![
                    (format!("pos = [1, 1]{POS}"), format!("pos = [3, 1]{POS}")),
                    ("pos = [3, 1]\n".into(), "pos = [1, 1]\n".into()),
                ],
            ),
            (
                dock(1, Rename("曲".into())),
                vec![
                    (
                        "action = { type = \"page\", to = \"music\" }\n".into(),
                        "action = { type = \"page\", to = \"曲\" }\n".into(),
                    ),
                    ("id = \"music\"\n".into(), "id = \"曲\"\n".into()),
                ],
            ),
            (
                dock(1, PageEdit::Grid(Grid { columns: 6, rows: 2 })),
                vec![(
                    "grid = { columns = 6, rows = 1 }    # このページだけの列と行。省略すると [dock] の grid\n"
                        .into(),
                    "grid = { columns = 6, rows = 2 }    # このページだけの列と行。省略すると [dock] の grid\n"
                        .into(),
                )],
            ),
            (
                board(Tile(2, TileEdit::set("show", list(&["disk", "cpu"])))),
                vec![(
                    "show = [\"cpu\", \"gpu\", \"memory\", \"vram\"]\n".into(),
                    "show = [\"disk\", \"cpu\"]\n".into(),
                )],
            ),
        ] {
            let after = edited(EXAMPLE, change);
            let changed = changed_lines(EXAMPLE, &after);
            let expected = expected.iter();
            let expected: Vec<_> = expected.map(|(a, b)| (a.as_str(), b.as_str())).collect();
            assert_eq!(changed, expected);
        }
    }

    #[test]
    fn omitted_span_and_items_are_added_below_the_others() {
        let resized = edited(EXAMPLE, dock(0, Tile(3, TileEdit::Place(at([6, 1, 2, 1])))));
        let button = "pos = [4, 1]\nlabel = \"範囲を撮影\"\nicon = { glyph = \"E722\" }\n\
                      action = { type = \"keys\", keys = \"Win+Shift+S\" }\n";
        let expected = format!("{}span = [2, 1]\n", button.replace("[4, 1]", "[6, 1]"));
        assert_eq!(resized, EXAMPLE.replace(button, &expected));

        let moved = edited(EXAMPLE, dock(0, Tile(3, TileEdit::Place(at([6, 1, 1, 1])))));
        assert_eq!(
            moved,
            EXAMPLE.replace("pos = [4, 1]\nlabel = \"範", "pos = [6, 1]\nlabel = \"範")
        );
    }

    #[test]
    fn pairs_written_over_several_lines_keep_their_comments() {
        let after = edited(BUSY, dock(0, Tile(0, TileEdit::Place(at([2, 1, 7, 2])))));
        let expected = BUSY
            .replace("[ 1, # 列\n          2 ]", "[ 2, # 列\n          1 ]")
            .replace("[8,1]", "[7,2]");
        assert_eq!(after, expected);
    }

    #[test]
    fn new_tile_follows_the_last_one_of_its_page() {
        let after = edited(EXAMPLE, dock(0, Add(Kind::Clock, at([6, 1, 2, 2]), vec![])));
        let last = "widget = \"media\"\npos = [8, 1]\nspan = [5, 2]\n";
        let new = "\n[[pages.tiles]]\nwidget = \"clock\"\npos = [6, 1]\nspan = [2, 2]\n";
        assert_eq!(after, EXAMPLE.replace(last, &[last, new].concat()));

        // タイルのないページ。
        let empty = "version = 1\n[[pages]]\nid = \"a\" # 名前\n\n# 次\n[[pages]]\nid = \"b\"\n";
        let after = edited(empty, dock(0, Add(Kind::Media, at([1, 1, 1, 1]), vec![])));
        let new = "\n[[pages.tiles]]\nwidget = \"media\"\npos = [1, 1]\n";
        assert_eq!(after, empty.replace("名前\n", &["名前\n", new].concat()));
    }

    #[test]
    fn copy_has_everything_but_the_comment_above() {
        let after = edited(NOTED, dock(0, Tile(0, TileEdit::Copy(at([1, 2, 1, 1])))));
        let button = "  [[pages.tiles]]
  widget = \"button\"
  pos = [1, 1]
  label = \"A\"
  # 行き先
  [pages.tiles.action]
  type = \"page\" # 種類
  to = \"b\" # b へ
";
        let copy = format!(
            "{button}\n{}",
            button.replace("pos = [1, 1]", "pos = [1, 2]")
        );
        assert_eq!(after, NOTED.replace(button, &copy));
        let tiles = &contents(&read(&after).pages)[0].2;
        assert_eq!(tiles.len(), 3);
        assert_eq!(tiles[1], tiles[0].replace("row: 1", "row: 2"));
    }

    #[test]
    fn removed_tile_leaves_the_comment_above_to_what_follows() {
        let removed = |text, page, tile| edited(text, dock(page, Tile(tile, TileEdit::Remove)));
        let tile = "[[pages.tiles]]
widget = \"button\"
pos = [1, 1]                        # 列、行。左上が [1, 1]
span = [1, 2]                       # 幅、高さ。省略すると [1, 1]
label = \"メモ帳\"
action = { type = \"launch\", path = 'C:\\Windows\\System32\\notepad.exe' }
";
        assert_eq!(removed(EXAMPLE, 0, 0), EXAMPLE.replace(tile, ""));

        // コメントがなければ、上の空行も消える。
        let tile = "\n[[pages.tiles]]\nwidget = \"button\"\npos = [4, 1]\nlabel = \"範囲を撮影\"\n\
                    icon = { glyph = \"E722\" }\naction = { type = \"keys\", keys = \"Win+Shift+S\" }\n";
        assert_eq!(removed(EXAMPLE, 0, 3), EXAMPLE.replace(tile, ""));

        // 見出しで書いた中の表も消えるが、間に挟まった別の表は残る。
        let button =
            &NOTED[NOTED.find("  [[pages.tiles]]").unwrap()..NOTED.find("  # 行き先").unwrap()];
        let action = &NOTED
            [NOTED.find("  [pages.tiles.action]").unwrap()..NOTED.find("\n# 見た目").unwrap()];
        let expected = NOTED.replace(button, "").replace(action, "");
        assert_eq!(removed(NOTED, 0, 0), expected);

        // ファイルの最後のタイル。
        let last = &NOTED[NOTED.rfind("[[pages.tiles]]").unwrap()..NOTED.find("# おわり").unwrap()];
        assert_eq!(removed(NOTED, 1, 0), NOTED.replace(last, ""));
    }

    #[test]
    fn removed_page_takes_its_tiles_and_leaves_the_comments() {
        let text = NOTED.replace("to = \"b\"", "to = \"a\"");
        let after = edited(&text, dock(1, Remove));
        let page = "[[pages]]\nid = \"b\"\ngrid = { columns = 6, rows = 1 } # 1行だけ\n";
        let tile = &text[text.rfind("[[pages.tiles]]").unwrap()..text.find("# おわり").unwrap()];
        assert_eq!(after, text.replace(page, "").replace(tile, ""));
        assert_eq!(contents(&read(&after).pages).len(), 1);

        // 行き先にしているボタンがあれば、読めない設定になる。
        let error = crate::config::parse(&edited(NOTED, dock(1, Remove)), "".as_ref());
        assert!(
            error
                .unwrap_err()
                .message()
                .contains("「b」のページはありません")
        );
    }

    #[test]
    fn swapped_pages_take_their_tiles_and_comments_along() {
        for text in [EXAMPLE, NOTED] {
            let after = edited(text, dock(0, SwapWithNext));
            let [first, second] = &contents(&read(text).pages)[..] else {
                panic!("ページは2つ");
            };
            assert_eq!(
                contents(&read(&after).pages),
                [second.clone(), first.clone()]
            );
            assert_eq!(edited(&after, dock(0, SwapWithNext)), text);
        }
        let after = edited(EXAMPLE, dock(0, SwapWithNext));
        let main = &EXAMPLE[EXAMPLE.find("\n# ページは [[pages]]").unwrap()
            ..EXAMPLE.find("\n[[pages]]\nid = \"music\"").unwrap()];
        let music = &EXAMPLE[EXAMPLE.find("\n[[pages]]\nid = \"music\"").unwrap()
            ..EXAMPLE
                .find("\n# ダッシュボードは、ドックを残した")
                .unwrap()];
        let expected = EXAMPLE.replace(&[main, music].concat(), &[music, main].concat());
        assert_eq!(after, expected);

        // 間に挟まった、別の表は動かない。
        let after = edited(NOTED, dock(0, SwapWithNext));
        let look = after.find("[look]").unwrap();
        let dashboard = after.find("[[dashboard.pages]]").unwrap();
        assert!(look < dashboard, "{after}");
    }

    #[test]
    fn new_page_follows_the_one_before_it() {
        let new = "\n[[pages]]\nid = \"空\"\n";
        let after = edited(EXAMPLE, dock(1, Insert("空".into())));
        let next = "\n[[pages]]\nid = \"music\"";
        assert_eq!(after, EXAMPLE.replace(next, &[new, next].concat()));

        let after = edited(EXAMPLE, dock(2, Insert("空".into())));
        let next = "\n# ダッシュボードは、ドックを残した";
        assert_eq!(after, EXAMPLE.replace(next, &[new, next].concat()));

        assert!(dock(3, Insert("空".into())).apply(EXAMPLE).is_err());
    }

    #[test]
    fn dashboard_gets_its_first_page() {
        let dock = "version = 1\n\n[[pages]]\nid = \"main\"\n";
        let new = "\n[[dashboard.pages]]\nid = \"board\"\n";
        for text in [
            dock.to_owned(),
            format!("{dock}\n[dashboard]\nanimation = \"none\" # 動き\n"),
            format!("{dock}\n[dashboard]\n"),
        ] {
            let after = edited(&text, board(Insert("board".into())));
            assert_eq!(after, [&text, new].concat());
            assert_eq!(contents(&read(&after).dashboard.unwrap().pages).len(), 1);
        }
        for text in [
            "version = 1\ndashboard.animation = \"none\"\n[[pages]]\nid = \"main\"\n",
            "version = 1\ndashboard = { animation = \"none\" }\n[[pages]]\nid = \"main\"\n",
            "version = 1\n[dashboard]\npages = []\n[[pages]]\nid = \"main\"\n",
        ] {
            let after = edited(text, board(Insert("board".into())));
            assert!(read(&after).dashboard.is_some(), "{after}");
        }
    }

    #[test]
    fn page_is_renamed_only_in_its_own_pages() {
        let after = edited(NOTED, dock(1, Rename("c".into())));
        let changed = changed_lines(NOTED, &after);
        assert_eq!(
            changed,
            [
                ("  to = \"b\" # b へ\n", "  to = \"c\" # b へ\n"),
                ("id = \"b\"\n", "id = \"c\"\n"),
            ]
        );
        assert_eq!(read(&after).dashboard, read(NOTED).dashboard);
    }

    #[test]
    fn items_are_written_and_removed() {
        let set = |text: &str, tile, key, value| {
            edited(text, dock(0, Tile(tile, TileEdit::set(key, value))))
        };
        let clock = "version = 1\n[[pages]]\nid = \"a\"\n[[pages.tiles]]\nwidget = \"clock\" # 時計\npos = [1, 1]\n";
        let off = set(clock, 0, "date", Some(Setting::Switch(false)));
        assert_eq!(off, format!("{clock}date = false\n"));
        let on = set(&off, 0, "date", Some(Setting::Switch(true)));
        assert_eq!(on, format!("{clock}date = true\n"));
        let color = set(&on, 0, "accent", Some(Setting::Color(Rgb(0x2dd4bf))));
        assert_eq!(color, format!("{clock}date = true\naccent = \"#2DD4BF\"\n"));
        assert_eq!(set(&color, 0, "accent", None), on);
        assert_eq!(set(&on, 0, "accent", None), on, "もうない");
        // `date` のない時計に、並びを書くことはできない。
        let list = set(clock, 0, "show", list(&["cpu", "gpu"]));
        assert_eq!(list, format!("{clock}show = [\"cpu\", \"gpu\"]\n"));
    }

    /// ボタンの書き方ごとの設定と、`(中身, 前, 後)`。中身を書くと、前の行だけが後の行に変わる。
    #[test]
    fn button_is_edited_the_way_it_is_written() {
        let tile = |rest: &str| {
            format!(
                "version = 1\n[[pages]]\nid = \"a\"\n[[pages.tiles]]\nwidget = \"button\"\n\
                 pos = [1, 1]\n{rest}\n# 次\n[[pages]]\nid = \"b\"\n[[dashboard.pages]]\nid = \"c\"\n"
            )
        };
        let line = tile(
            "label = \"A\" # 名前\nicon = {glyph=\"E714\"} # 絵\n\
             action = { type = 'launch', path = \"C:\\\\a.exe\", args = [\"1\", '2'] } # 動作\n",
        );
        let headed = tile(
            "label = \"A\"\n\n# 絵の上\n[pages.tiles.icon] # 絵\nglyph = \"E714\"\n\n\
             # 動作の上\n[pages.tiles.action] # 動作\n# 種類\ntype = \"launch\" # 開く\n\
             # 場所\npath = 'C:\\a.exe' # 本体\n# 渡すもの\nargs = [\n  \"1\", # 一\n  \"2\",\n]\n",
        );
        let dotted = tile(
            "label = \"A\"\nicon.glyph = \"E714\" # 絵\naction.type = \"launch\" # 開く\n\
             # 場所\naction.path = 'C:\\a.exe' # 本体\n",
        );
        let several = tile(
            "label = \"A\"\naction = {\n  type = \"launch\", # 開く\n  path = 'C:\\a.exe', # 本体\n}\n",
        );

        let file = || vec![icon(Icon::File("C:\\絵.png".into()))];
        let act = |new: &Action| vec![action(&line, new)];
        let all = "args = [\n  \"1\", # 一\n  \"2\",\n]\n";
        for (text, fields, changes) in [
            (
                &line,
                vec![label("")],
                vec![("label = \"A\"", "label = \"\"")],
            ),
            // 円記号のあるパスは、`'…'` で書く。
            (
                &line,
                file(),
                vec![("{glyph=\"E714\"}", "{ file = 'C:\\絵.png' }")],
            ),
            (
                &line,
                vec![icon(Icon::Glyph('\u{E8D6}'))],
                vec![("E714", "E8D6")],
            ),
            (
                &line,
                vec![icon(Icon::Target)],
                vec![("icon = {glyph=\"E714\"} # 絵\n", "")],
            ),
            (
                &line,
                act(&launch("C:\\a.exe", &["1", "3"])),
                vec![("'2'", "\"3\"")],
            ),
            (
                &line,
                act(&launch("C:\\b.exe", &[])),
                vec![(
                    "{ type = 'launch', path = \"C:\\\\a.exe\", args = [\"1\", '2'] }",
                    "{ type = 'launch', path = 'C:\\b.exe' }",
                )],
            ),
            (
                &line,
                act(&keys("ctrl+m")),
                vec![(
                    "{ type = 'launch', path = \"C:\\\\a.exe\", args = [\"1\", '2'] }",
                    "{ type = \"keys\", keys = \"Ctrl+M\" }",
                )],
            ),
            (
                &line,
                act(&Action::Dashboard),
                vec![(
                    "{ type = 'launch', path = \"C:\\\\a.exe\", args = [\"1\", '2'] }",
                    "{ type = \"dashboard\" }",
                )],
            ),
            // 見出しで書いた表は、変わる行だけを書き、上のコメントは残す。
            (
                &headed,
                file(),
                vec![("glyph = \"E714\"\n", "file = 'C:\\絵.png'\n")],
            ),
            (
                &headed,
                vec![icon(Icon::Target)],
                vec![("[pages.tiles.icon] # 絵\nglyph = \"E714\"\n", "")],
            ),
            (
                &headed,
                act(&launch("C:\\b.exe", &["1"])),
                vec![("a.exe", "b.exe"), ("  \"2\",\n", "")],
            ),
            (
                &headed,
                act(&turn(&line, 1)),
                vec![
                    // 足す項目は、残った項目のすぐ下に書く。
                    (
                        "type = \"launch\" # 開く\n",
                        "type = \"page\" # 開く\nto = \"b\"\n",
                    ),
                    ("path = 'C:\\a.exe' # 本体\n", ""),
                    (all, ""),
                ],
            ),
            (
                &headed,
                vec![("action", None)],
                vec![
                    (
                        "[pages.tiles.action] # 動作\n# 種類\ntype = \"launch\" # 開く\n",
                        "",
                    ),
                    ("# 場所\npath = 'C:\\a.exe' # 本体\n# 渡すもの\n", ""),
                    (all, ""),
                ],
            ),
            // `action.type = …` と書いた表。
            (
                &dotted,
                vec![icon(Icon::Target)],
                vec![("icon.glyph = \"E714\" # 絵\n", "")],
            ),
            (
                &dotted,
                act(&launch("C:\\b.exe", &[])),
                vec![("a.exe", "b.exe")],
            ),
            (
                &dotted,
                vec![("action", None)],
                vec![
                    ("action.type = \"launch\" # 開く\n", ""),
                    ("action.path = 'C:\\a.exe' # 本体\n", ""),
                ],
            ),
            // 何行かに分けて書いた `{ … }`。
            (
                &several,
                act(&launch("C:\\b.exe", &[])),
                vec![("a.exe", "b.exe")],
            ),
        ] {
            for text in [text.clone(), text.replace('\n', "\r\n")] {
                let after = edited(&text, dock(0, set(0, fields.clone())));
                let expected = changes.iter().fold(text.clone(), |text, (from, to)| {
                    let [from, to] = [from, to].map(|part| match text.contains('\r') {
                        true => part.replace('\n', "\r\n"),
                        false => (*part).to_owned(),
                    });
                    assert_eq!(text.matches(&from).count(), 1, "{from}\n{text}");
                    text.replace(&from, &to)
                });
                assert_eq!(after, expected, "{fields:?}");
                read(&after);
            }
        }
        // 種類が変わっても、読める設定になる。
        for text in [&dotted, &several] {
            for new in [
                keys("F9"),
                keys("A A"),
                Action::Dashboard,
                Action::Settings,
                turn(&line, 1),
            ] {
                let after = edited(text, dock(0, set(0, act(&new))));
                let written = &contents(&read(&after).pages)[0].2[0];
                let kind = format!("{:?}", new);
                let kind = kind.split('(').next().unwrap();
                assert!(written.contains(kind), "{after}");
            }
        }
    }

    #[test]
    fn several_keys_are_written_as_a_list() {
        let line = |keys: &str| format!("action = {{ type = \"keys\", keys = {keys} }} # 送る\n");
        let tile = "version = 1\n[[pages]]\nid = \"a\"\n[[pages.tiles]]\n\
                    widget = \"button\"\npos = [1, 1]\nlabel = \"\"\n";
        let mut text = [tile, &line("'f5'")].concat();
        for (chords, written) in [
            ("Ctrl+K Ctrl+S", "[\"Ctrl+K\", \"Ctrl+S\"]"),
            ("A A S", "[\"A\", \"A\", \"S\"]"),
            ("A", "\"A\""),
        ] {
            text = edited(&text, dock(0, set(0, vec![action(&text, &keys(chords))])));
            assert_eq!(text, [tile, &line(written)].concat());
            read(&text);
        }
    }

    #[test]
    fn button_gets_its_contents_with_the_tile() {
        let app = launch("shell:AppsFolder\\a!b", &[]);
        let fields = vec![label("計算"), action(EXAMPLE, &app)];
        let add = |fields| {
            edited(
                EXAMPLE,
                dock(0, Add(Kind::Button, at([6, 1, 1, 2]), fields)),
            )
        };
        let last = "widget = \"media\"\npos = [8, 1]\nspan = [5, 2]\n";
        let new = "\n[[pages.tiles]]\nwidget = \"button\"\npos = [6, 1]\nspan = [1, 2]\nlabel = \"計算\"\n";
        let opens = "action = { type = \"launch\", path = 'shell:AppsFolder\\a!b' }\n";
        assert_eq!(
            add(fields),
            EXAMPLE.replace(last, &[last, new, opens].concat())
        );

        let empty = add(vec![label("計算")]);
        assert_eq!(empty, EXAMPLE.replace(last, &[last, new].concat()));
        let tiles = &contents(&read(&empty).pages)[0].2;
        assert!(tiles[7].contains("action: None"), "{}", tiles[7]);
    }

    #[test]
    fn numbers_over_several_lines_keep_their_comments() {
        let text = "version = 1\n[[pages]]\nid = \"main\"\n[[pages.tiles]]\n\
                    widget = \"timer\"\npos = [1, 1]\n\
                    minutes = [\n  3, # 紅茶\n  25,\n]\n";
        let set = |numbers: &[u32]| {
            let setting = Setting::Numbers(numbers.to_vec());
            let after = edited(
                text,
                dock(0, Tile(0, TileEdit::set("minutes", Some(setting)))),
            );
            after[after.find("minutes").unwrap()..].to_owned()
        };
        assert_eq!(set(&[3, 25]), "minutes = [\n  3, # 紅茶\n  25,\n]\n");
        assert_eq!(
            set(&[5, 25, 60]),
            "minutes = [\n  5, # 紅茶\n  25,\n  60,\n]\n"
        );
    }

    #[test]
    fn list_over_several_lines_keeps_its_shape() {
        let show = |names: &[&str]| {
            let after = edited(NOTED, dock(0, Tile(1, TileEdit::set("show", list(names)))));
            let start = after.find("show = ").unwrap();
            after[start..start + after[start..].find("]\n").unwrap() + 2].to_owned()
        };
        assert_eq!(
            show(&["gpu", "disk:D", "cpu"]),
            "show = [\n  # 先頭\n  \"gpu\",\n  \"disk:D\", # 絵を描く\n  \"cpu\",\n]\n"
        );
        assert_eq!(
            show(&["cpu", "gpu", "disk:D", "vram"]),
            "show = [\n  # 先頭\n  \"cpu\",\n  \"gpu\", # 絵を描く\n  \"disk:D\",\n  \"vram\",\n]\n"
        );
        assert_eq!(
            show(&["cpu", "gpu"]),
            "show = [\n  # 先頭\n  \"cpu\",\n  \"gpu\", # 絵を描く\n]\n"
        );
        assert_eq!(
            show(&["gpu"]),
            "show = [\n  # 先頭\n  \"gpu\", # 絵を描く\n]\n"
        );
    }

    #[test]
    fn pages_written_on_one_line_are_edited_too() {
        let text = "\
version = 1
pages = [{ id = \"a\", tiles = [{ widget = \"media\", pos = [2, 1] }] }, { id = \"b\" }] # ページ
[dashboard]
pages = [{ id = \"c\", tiles = [{ widget = \"clock\", pos = [1, 1], accent = \"#112233\" }] }]
";
        for (change, before, after) in [
            (
                dock(0, Remove),
                "{ id = \"a\", tiles = [{ widget = \"media\", pos = [2, 1] }] }, ",
                "",
            ),
            (dock(1, Rename("d".into())), "\"b\"", "\"d\""),
            (
                dock(2, Insert("d".into())),
                "{ id = \"b\" }",
                "{ id = \"b\" }, { id = \"d\" }",
            ),
            (
                dock(1, Add(Kind::Clock, at([1, 1, 2, 2]), vec![])),
                "{ id = \"b\" }",
                "{ id = \"b\", tiles = [{ widget = \"clock\", pos = [1, 1], span = [2, 2] }] }",
            ),
            (
                dock(0, Tile(0, TileEdit::Copy(at([3, 1, 1, 1])))),
                "pos = [2, 1] }]",
                "pos = [2, 1] }, { widget = \"media\", pos = [3, 1] }]",
            ),
            (
                dock(0, Tile(0, TileEdit::Remove)),
                "{ widget = \"media\", pos = [2, 1] }",
                "",
            ),
            (
                dock(0, Tile(0, TileEdit::Place(at([4, 1, 1, 1])))),
                "[2, 1]",
                "[4, 1]",
            ),
            (
                dock(0, SwapWithNext),
                "{ id = \"a\", tiles = [{ widget = \"media\", pos = [2, 1] }] }, { id = \"b\" }",
                "{ id = \"b\" }, { id = \"a\", tiles = [{ widget = \"media\", pos = [2, 1] }] }",
            ),
            (
                dock(
                    0,
                    Tile(
                        0,
                        TileEdit::set("accent", Some(Setting::Color(Rgb(0x112233)))),
                    ),
                ),
                "pos = [2, 1] }",
                "pos = [2, 1], accent = \"#112233\" }",
            ),
            (
                board(Tile(0, TileEdit::set("accent", None))),
                ", accent = \"#112233\"",
                "",
            ),
        ] {
            let found = edited(text, change.clone());
            // 1行の中の空白は、toml_edit が決める。
            let bare = |text: &str| text.replace(' ', "");
            let expected = text.replace(before, after);
            assert_eq!(bare(&found), bare(&expected), "{change:?}");
            assert!(found.contains(" # ページ\n"), "{found}");
        }
    }

    #[test]
    fn page_or_tile_that_is_gone_is_reported() {
        for change in [
            dock(9, Remove),
            dock(9, Rename("a".into())),
            dock(1, SwapWithNext),
            dock(0, Tile(9, TileEdit::Remove)),
            dock(0, Tile(9, TileEdit::Place(at([1, 1, 1, 1])))),
            dock(0, Tile(9, TileEdit::Copy(at([1, 1, 1, 1])))),
            dock(0, Tile(0, TileEdit::SwapWith(9))),
            dock(9, Add(Kind::Media, at([1, 1, 1, 1]), vec![])),
        ] {
            let error = change.apply(EXAMPLE).expect_err(&format!("{change:?}"));
            assert!(error.message().contains("見つかりません"), "{error}");
        }
    }

    /// 足し忘れると、種類を替えたときに前の項目が残り、書き換えが通らない。
    #[test]
    fn every_key_of_a_tile_is_either_shared_or_removed_with_its_kind() {
        // 知らない項目を書くと、誤りの文に、使える項目が全部並ぶ。
        let error = toml::from_str::<schema::Tile>("unknown = 1").err().unwrap();
        let (_, known) = error.message().split_once("expected one of ").unwrap();
        let mut known: Vec<_> = known.split('`').skip(1).step_by(2).collect();
        let shared = ["widget", "pos", "span", "accent", "background", "text"];
        let mut listed = [&shared[..], &OWN[..]].concat();
        known.sort_unstable();
        listed.sort_unstable();
        assert_eq!(known, listed);
    }

    #[test]
    fn tile_becomes_any_other_kind_and_keeps_its_place_and_colors() {
        let kinds = [
            (
                "button",
                "label = \"a\"\nicon = { glyph = \"E714\" }\naction = { type = \"keys\", keys = \"F9\" }",
            ),
            ("clock", "date = false\nseconds = true"),
            ("calendar", "holidays = false\nevents = false"),
            ("events", "location = false"),
            ("media", "artwork = false"),
            ("agents", "replies = false"),
            ("timer", "minutes = [1]"),
            ("system", "show = [\"cpu\"]"),
            ("usage", "show = [\"codex\"]"),
            (
                "picture",
                "path = 'C:\\a.png'\nfit = \"contain\"\nalign = [10, 20]\nevery = 5\nshuffle = true",
            ),
        ];
        // 表の中に直に書いた形でも、前の項目は残らない。
        let nested = (
            "button",
            "label = \"a\"\n[pages.tiles.action]\ntype = \"keys\"\nkeys = \"F9\"",
        );
        for (name, own) in kinds.into_iter().chain([nested]) {
            let text = format!(
                "version = 1\n[[pages]]\nid = \"a\"\n[[pages.tiles]]\nwidget = \"{name}\"\n\
                 pos = [2, 1]\nspan = [3, 2]\naccent = \"#112233\"\n{own}\n"
            );
            let old = read(&text);
            let old = &old.pages.get(old.pages.id(0)).tiles[0];
            for kind in crate::widgets::items::ADDABLE {
                let fields = match kind {
                    Kind::Button => vec![label("b")],
                    _ => vec![],
                };
                let change = dock(0, Tile(0, TileEdit::Become(kind, fields)));
                let config = read(&edited(&text, change));
                let tile = &config.pages.get(config.pages.id(0)).tiles[0];
                assert_eq!(tile.widget.kind(), kind, "{name}");
                assert_eq!((tile.place, tile.colors), (old.place, old.colors), "{name}");
            }
        }
    }
}
