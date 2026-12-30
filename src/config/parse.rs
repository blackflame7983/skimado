//! TOML を読み、検証済みの `Config` に変える。

use std::{ops::Range, path::Path, sync::Arc};

use toml::Spanned;

use super::{
    Action, Animation, Board, Button, Config, ConfigError, Dashboard, DockConfig, Edge, Grid, Icon,
    Key, KeyChord, Kind, MonitorSelector, Page, PageId, Pages, Place, Plugin, Swipe, Tile,
    TileColors, View, Widget, calendar, explain::explain, look, picture, schema, system, timer,
    usage,
};

/// ダッシュボードを開く指定があるのに、ページがないときの文。
const NO_DASHBOARD: &str =
    "ダッシュボードのページがありません。[[dashboard.pages]] を1つ以上書いてください";

/// 相対パスは `dir` から数える。
pub fn parse(text: &str, dir: &Path) -> Result<Config, ConfigError> {
    let source = Source { text, dir };
    let raw = read(source)?;
    let look = look::look(source, raw.look)?;
    let dock = Dock::new(source, raw.dock, look.gap)?;
    let has_dashboard = !raw.dashboard.pages.is_empty();
    let grid = |raw| dock.page_grid(source, raw);
    let Some(pages) = pages(source, raw.pages, has_dashboard, grid)? else {
        return Err(ConfigError::new(
            "設定ファイルにページがありません。[[pages]] を1つ以上書いてください",
        ));
    };
    let dashboard = dashboard(source, raw.dashboard, raw.hotkeys.dashboard)?;

    Ok(Config {
        monitor: match raw.monitor.select {
            None | Some(schema::MonitorSelector::Auto) => MonitorSelector::Auto,
            Some(schema::MonitorSelector::Primary) => MonitorSelector::Primary,
            Some(schema::MonitorSelector::Name(name)) => MonitorSelector::Name(name),
        },
        dock: dock.config,
        pages: Arc::new(pages),
        dashboard,
        swipe: {
            let default = Swipe::default();
            Swipe {
                pages: raw.swipe.pages.unwrap_or(default.pages),
                dashboard: raw.swipe.dashboard.unwrap_or(default.dashboard),
                wheel: raw.swipe.wheel.unwrap_or(default.wheel),
            }
        },
        look,
        plugins: [
            (Plugin::AmazonMusic, raw.plugins.amazon_music),
            (Plugin::ClaudeCode, raw.plugins.claude_code),
            (Plugin::Codex, raw.plugins.codex),
            (Plugin::Orca, raw.plugins.orca),
            (Plugin::T3Code, raw.plugins.t3_code),
        ]
        .into_iter()
        .filter_map(|(plugin, is_on)| is_on?.then_some(plugin))
        .collect(),
        assistant: raw.plugins.assistant.unwrap_or_default(),
        calendars: Arc::new(calendar::calendars(source, raw.calendars)?),
    })
}

/// `board` のタイルの中身だけを、ページごとに読む。場所は確かめないので、並べている途中でも読める。
pub fn widgets(text: &str, dir: &Path, board: Board) -> Result<Vec<Vec<Widget>>, ConfigError> {
    let source = Source { text, dir };
    let raw = read(source)?;
    let has_dashboard = !raw.dashboard.pages.is_empty();
    let pages = match board {
        Board::Dock => raw.pages,
        Board::Dashboard => raw.dashboard.pages,
    };
    let ids: Vec<_> = pages.iter().map(|page| page.id.clone()).collect();
    let targets = Targets {
        pages: &ids,
        has_dashboard,
    };
    let tile = |raw| Ok(widget(source, raw, targets)?.0);
    let page = |page: schema::Page| page.tiles.into_iter().map(tile).collect();
    pages.into_iter().map(page).collect()
}

fn read(source: Source) -> Result<schema::Config, ConfigError> {
    let raw: schema::Config = toml::from_str(source.text)
        .map_err(|error| source.error(error.span(), explain(error.message())))?;
    match raw.version.get_ref() {
        1 => Ok(raw),
        _ => Err(source.error(raw.version.span(), "version は 1 にしてください")),
    }
}

/// ページがなければ `None`。
fn dashboard(
    source: Source,
    raw: schema::Dashboard,
    hotkey: Option<Spanned<String>>,
) -> Result<Option<Dashboard>, ConfigError> {
    let default = match raw.grid {
        Some(raw) => grid(source, &raw)?,
        None => Dashboard::GRID,
    };
    // 1マスの大きさはモニターで決まるので、小さすぎても、ここではわからない。
    let grid = |raw: Option<_>| raw.map_or(Ok(default), |raw| grid(source, &raw));
    let Some(pages) = pages(source, raw.pages, true, grid)? else {
        return match hotkey {
            Some(hotkey) => Err(source.error(hotkey.span(), NO_DASHBOARD)),
            None => Ok(None),
        };
    };
    Ok(Some(Dashboard {
        pages: Arc::new(pages),
        hotkey: hotkey
            .map(|hotkey| hotkey_chord(source, &hotkey))
            .transpose()?,
        animation: match raw.animation {
            None => Animation::default(),
            Some(schema::Animation::Slide) => Animation::Slide,
            Some(schema::Animation::Bounce) => Animation::Bounce,
            Some(schema::Animation::None) => Animation::None,
        },
    }))
}

/// ホットキーにできる組み合わせ。どのアプリを使っていても、そのアプリには届かなくなる。
fn hotkey_chord(source: Source, raw: &Spanned<String>) -> Result<KeyChord, ConfigError> {
    let error = |message: String| source.error(raw.span(), message);
    let chord: KeyChord = raw.get_ref().parse().map_err(error)?;
    match chord.key {
        Key::Function(key) if key.number() == 12 && !chord.has_modifier() => Err(error(format!(
            "「{chord}」は、Windows がデバッガーのために使うので、ショートカットキーにできません。\
             別のキーにしてください"
        ))),
        Key::Function(_) => Ok(chord),
        _ if chord.has_modifier() => Ok(chord),
        _ => Err(error(format!(
            "「{chord}」をショートカットキーにすると、ふだんの入力ができなくなります。\
             Ctrl、Alt、Win のどれかを付けるか、F1〜F24 にしてください"
        ))),
    }
}

/// `[[pages]]` か `[[dashboard.pages]]` の並び。1つもなければ `None`。
///
/// `page_grid` は、ページの `grid` から、使うグリッドを決める。
fn pages(
    source: Source,
    raw: Vec<schema::Page>,
    has_dashboard: bool,
    page_grid: impl Fn(Option<Spanned<schema::Grid>>) -> Result<Grid, ConfigError>,
) -> Result<Option<Pages>, ConfigError> {
    let ids: Vec<_> = raw.iter().map(|page| page.id.clone()).collect();
    for (index, id) in ids.iter().enumerate() {
        if let Some(first) = ids[..index].iter().find(|first| *first == id) {
            return Err(source.error(
                id.span(),
                format!(
                    "ページの id「{}」は、{} 行目ですでに使っています",
                    id.get_ref(),
                    source.line(first.span())
                ),
            ));
        }
    }
    let targets = Targets {
        pages: &ids,
        has_dashboard,
    };
    let mut pages = raw
        .into_iter()
        .map(|page| {
            let grid = page_grid(page.grid)?;
            let tiles = tiles(source, page.tiles, grid, targets)?;
            let id = page.id.into_inner();
            Ok(Page { id, grid, tiles })
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter();
    Ok(pages.next().map(|first| Pages {
        first,
        rest: pages.collect(),
    }))
}

/// ボタンで切り替えられる先。
#[derive(Clone, Copy)]
struct Targets<'a> {
    /// 同じ並びにあるページの `id`。
    pages: &'a [Spanned<String>],
    has_dashboard: bool,
}

/// 読んでいる TOML。エラーに行番号を付ける。
#[derive(Clone, Copy)]
pub struct Source<'a> {
    text: &'a str,
    pub dir: &'a Path,
}

impl<'a> Source<'a> {
    pub fn new(text: &'a str, dir: &'a Path) -> Self {
        Self { text, dir }
    }

    fn line(self, at: Range<usize>) -> usize {
        // ファイルの終わりで見つかった誤りは、最後の改行の次ではなく、最後の行の誤りとして示す。
        let end = at.start.min(self.text.len().saturating_sub(1));
        let before = &self.text.as_bytes()[..end];
        before.iter().filter(|&&byte| byte == b'\n').count() + 1
    }

    pub fn error(
        self,
        at: impl Into<Option<Range<usize>>>,
        message: impl Into<String>,
    ) -> ConfigError {
        ConfigError {
            line: at.into().map(|at| self.line(at)),
            message: message.into(),
        }
    }
}

/// `[dock]` の値と、それを書いた場所。
struct Dock {
    config: DockConfig,
    /// ページが `grid` を省いたときに使う。
    grid: Grid,
    /// タイルとタイルの間。
    gap: u32,
    /// 厚さが足りないときに示す場所。`[dock]` に何も書いていなければ `None`。
    at: Option<Range<usize>>,
}

impl Dock {
    fn new(source: Source, raw: schema::Dock, gap: u32) -> Result<Self, ConfigError> {
        let default = DockConfig::default();
        Ok(Self {
            at: raw
                .thickness
                .as_ref()
                .map(Spanned::span)
                .or(raw.grid.as_ref().map(Spanned::span))
                .or(raw.edge.as_ref().map(Spanned::span)),
            config: DockConfig {
                edge: raw.edge.map_or(default.edge, |edge| match edge.get_ref() {
                    schema::Edge::Bottom => Edge::Bottom,
                    schema::Edge::Top => Edge::Top,
                    schema::Edge::Left => Edge::Left,
                    schema::Edge::Right => Edge::Right,
                }),
                thickness: raw.thickness.map_or(default.thickness, Spanned::into_inner),
            },
            grid: match raw.grid {
                Some(raw) => grid(source, &raw)?,
                None => Grid::default(),
            },
            gap,
        })
    }

    /// ページが使うグリッド。ドックの厚さが足りなければエラーにする。
    fn page_grid(
        &self,
        source: Source,
        raw: Option<Spanned<schema::Grid>>,
    ) -> Result<Grid, ConfigError> {
        let (grid, at) = match raw {
            Some(raw) => (grid(source, &raw)?, Some(raw.span())),
            None => (self.grid, self.at.clone()),
        };
        let DockConfig { edge, thickness } = self.config;
        let min = grid.depth(edge, self.gap);
        if thickness < min {
            let layers = grid.layers(edge);
            let (unit, key) = if edge.is_vertical() {
                ("列", "columns")
            } else {
                ("行", "rows")
            };
            return Err(source.error(
                at,
                format!(
                    "thickness = {thickness} では、{layers} {unit}に {} px ずつ取れません。\
                     thickness を {min} 以上にするか、grid の {key} か [look] の gap を\
                     減らしてください",
                    Grid::MIN_CELL
                ),
            ));
        }
        Ok(grid)
    }
}

fn grid(source: Source, raw: &Spanned<schema::Grid>) -> Result<Grid, ConfigError> {
    let side = |value| {
        u8::try_from(value)
            .ok()
            .filter(|side| (1..=Grid::MAX).contains(side))
    };
    let &schema::Grid { columns, rows } = raw.get_ref();
    let (Some(columns), Some(rows)) = (side(columns), side(rows)) else {
        return Err(source.error(
            raw.span(),
            format!(
                "grid の columns と rows は、1 から {} までにしてください",
                Grid::MAX
            ),
        ));
    };
    Ok(Grid { columns, rows })
}

/// 1ページ分のタイルを、重ならないことを確かめながら並べる。
fn tiles(
    source: Source,
    raw: Vec<schema::Tile>,
    grid: Grid,
    targets: Targets,
) -> Result<Vec<Tile>, ConfigError> {
    let mut placed: Vec<(usize, String, Tile)> = Vec::with_capacity(raw.len());
    for raw in raw {
        let pos = raw.pos.span();
        let label = raw.label.as_ref().map(|label| label.get_ref().clone());
        let name = label.unwrap_or_else(|| raw.widget.get_ref().name().into());
        let tile = tile(source, raw, &name, grid, targets)?;
        let hidden = placed
            .iter()
            .find(|(_, _, other)| tile.place.overlaps(other.place));
        if let Some((line, other, _)) = hidden {
            return Err(source.error(
                pos,
                format!("「{name}」が、{line} 行目の「{other}」と重なります"),
            ));
        }
        placed.push((source.line(pos), name, tile));
    }
    Ok(placed.into_iter().map(|(_, _, tile)| tile).collect())
}

/// タイルの、中身のほかの項目。
struct Frame {
    pos: Spanned<Vec<u32>>,
    span: Option<Spanned<Vec<u32>>>,
    accent: Option<Spanned<String>>,
    background: Option<Spanned<String>>,
    text: Option<Spanned<String>>,
}

fn widget(
    source: Source,
    raw: schema::Tile,
    targets: Targets,
) -> Result<(Widget, Frame), ConfigError> {
    let schema::Tile {
        widget: kind,
        pos,
        span,
        label,
        icon,
        action,
        show,
        date,
        seconds,
        holidays,
        events,
        location,
        artwork,
        replies,
        minutes,
        path,
        fit,
        align,
        every,
        shuffle,
        accent,
        background,
        text,
    } = raw;
    let kind_name = kind.get_ref().name();
    // 決まった種類のタイルだけに書けるキーと、その種類。
    let keys = [
        ("label", label.as_ref().map(Spanned::span), "button"),
        ("icon", icon.as_ref().map(Spanned::span), "button"),
        ("action", action.as_ref().map(Spanned::span), "button"),
        ("date", date.as_ref().map(Spanned::span), "clock"),
        ("seconds", seconds.as_ref().map(Spanned::span), "clock"),
        ("holidays", holidays.as_ref().map(Spanned::span), "calendar"),
        ("events", events.as_ref().map(Spanned::span), "calendar"),
        ("location", location.as_ref().map(Spanned::span), "events"),
        ("artwork", artwork.as_ref().map(Spanned::span), "media"),
        ("replies", replies.as_ref().map(Spanned::span), "agents"),
        ("minutes", minutes.as_ref().map(Spanned::span), "timer"),
        ("path", path.as_ref().map(Spanned::span), "picture"),
        ("fit", fit.as_ref().map(Spanned::span), "picture"),
        ("align", align.as_ref().map(Spanned::span), "picture"),
        ("every", every.as_ref().map(Spanned::span), "picture"),
        ("shuffle", shuffle.as_ref().map(Spanned::span), "picture"),
    ];
    // `show` は、2つの種類が使う。
    let show_owner = match kind.get_ref() {
        Kind::Usage => "usage",
        _ => "system",
    };
    let show_key = ("show", show.as_ref().map(Spanned::span), show_owner);
    let unused = |&(_, ref at, owner): &(_, Option<_>, _)| at.is_some() && owner != kind_name;
    if let Some((key, at, owner)) = keys.into_iter().chain([show_key]).find(unused) {
        return Err(source.error(
            at,
            format!("{key} は {owner} のタイルだけに書けます。{kind_name} からは削除してください"),
        ));
    }
    let is_on = |value: Option<Spanned<bool>>, default| value.map_or(default, Spanned::into_inner);
    let widget = match kind.get_ref() {
        Kind::Button => {
            let missing = || source.error(kind.span(), "button のタイルには label が必要です");
            let action = action
                .map(|raw| self::action(source, raw, targets))
                .transpose()?;
            Widget::Button(Button {
                label: label.ok_or_else(missing)?.into_inner(),
                icon: self::icon(source, icon, action.as_ref())?,
                action,
            })
        }
        Kind::Media => Widget::Media {
            artwork: is_on(artwork, true),
        },
        Kind::Clock => Widget::View(View::Clock {
            date: is_on(date, true),
            seconds: is_on(seconds, false),
        }),
        Kind::Calendar => Widget::View(View::Calendar {
            holidays: is_on(holidays, true),
            events: is_on(events, true),
        }),
        Kind::Events => Widget::View(View::Events {
            location: is_on(location, true),
        }),
        Kind::System => Widget::View(View::System(system::metrics(source, show)?)),
        Kind::Volume => Widget::Volume,
        Kind::Microphone => Widget::Microphone,
        Kind::Brightness => Widget::Brightness,
        Kind::Timer => Widget::Timer(timer::minutes(source, minutes)?),
        Kind::Agents => Widget::Agents {
            replies: is_on(replies, true),
        },
        Kind::Usage => Widget::View(View::Usage(usage::products(source, show)?)),
        Kind::Picture => {
            let shuffle = is_on(shuffle, false);
            Widget::Picture(picture::picture(source, path, fit, align, every, shuffle)?)
        }
    };
    let frame = Frame {
        pos,
        span,
        accent,
        background,
        text,
    };
    Ok((widget, frame))
}

/// `name` は、エラーの中でタイルを指す名前。
fn tile(
    source: Source,
    raw: schema::Tile,
    name: &str,
    grid: Grid,
    targets: Targets,
) -> Result<Tile, ConfigError> {
    let (widget, frame) = widget(source, raw, targets)?;
    let Frame {
        pos,
        span,
        accent,
        background,
        text,
    } = frame;
    let pair = |value: &Spanned<Vec<u32>>| match value.get_ref()[..] {
        [first, second] if first > 0 && second > 0 => Some((first, second)),
        _ => None,
    };
    let Some((column, row)) = pair(&pos) else {
        return Err(source.error(
            pos.span(),
            "pos は [列, 行] の2つで、どちらも 1 から数えます",
        ));
    };
    let Some((width, height)) = span.as_ref().map_or(Some((1, 1)), pair) else {
        return Err(source.error(
            span.map(|span| span.span()),
            "span は [幅, 高さ] の2つで、どちらも 1 以上にしてください",
        ));
    };
    let (Some((column, width)), Some((row, height))) = (
        fit(column, width, grid.columns),
        fit(row, height, grid.rows),
    ) else {
        return Err(source.error(
            pos.span(),
            format!(
                "「{name}」が、{} 列 {} 行の grid からはみ出します\
                 （pos = [{column}, {row}]、span = [{width}, {height}]）",
                grid.columns, grid.rows
            ),
        ));
    };
    let place = Place {
        column,
        row,
        width,
        height,
    };
    let colors = TileColors {
        accent: look::color(source, "accent", accent)?,
        background: look::color(source, "background", background)?,
        text: look::color(source, "text", text)?,
    };
    Ok(Tile {
        place,
        colors,
        widget,
    })
}

/// 1 から数えて `start` 番目から `length` 個のマスが、`side` 個の中に収まるなら返す。
fn fit(start: u32, length: u32, side: u8) -> Option<(u8, u8)> {
    let (start, length) = (u8::try_from(start).ok()?, u8::try_from(length).ok()?);
    (start.checked_add(length)? - 1 <= side).then_some((start, length))
}

fn action(
    source: Source,
    raw: Spanned<schema::Action>,
    targets: Targets,
) -> Result<Action, ConfigError> {
    let at = raw.span();
    Ok(match raw.into_inner() {
        schema::Action::Launch { path, .. } if path.trim().is_empty() => {
            return Err(source.error(at, "launch の path が空です"));
        }
        schema::Action::Launch { path, args } => Action::Launch { path, args },
        schema::Action::Keys { keys } => {
            let keys = match keys {
                schema::Keys::One(key) => vec![key],
                schema::Keys::Several(keys) if keys.is_empty() => {
                    return Err(source.error(at, "keys が空です"));
                }
                schema::Keys::Several(keys) => keys,
            };
            let chords = keys.iter().map(|key| key.parse());
            let chords = chords.collect::<Result<_, String>>();
            Action::Keys(chords.map_err(|message| source.error(at, message))?)
        }
        schema::Action::Page { to } => {
            match targets.pages.iter().position(|id| *id.get_ref() == to) {
                Some(index) => Action::Page(PageId(index)),
                None => return Err(source.error(at, format!("id が「{to}」のページはありません"))),
            }
        }
        schema::Action::NextPage {} => Action::NextPage,
        schema::Action::Dashboard {} if targets.has_dashboard => Action::Dashboard,
        schema::Action::Dashboard {} => return Err(source.error(at, NO_DASHBOARD)),
        schema::Action::Settings {} => Action::Settings,
    })
}

/// `action` は、同じボタンの動作。
fn icon(
    source: Source,
    raw: Option<Spanned<schema::Icon>>,
    action: Option<&Action>,
) -> Result<Icon, ConfigError> {
    Ok(match raw {
        Some(icon) => {
            let at = icon.span();
            match icon.into_inner() {
                schema::Icon::Glyph(code) => Icon::Glyph(glyph(&code).ok_or_else(|| {
                    source.error(
                        at,
                        format!(
                            "glyph は Segoe Fluent Icons の番号を、\"E714\" のような4桁の\
                             16進数で書いてください（今は \"{code}\"）"
                        ),
                    )
                })?),
                schema::Icon::File(path) if path.trim().is_empty() => {
                    return Err(source.error(at, "icon の file が空です"));
                }
                schema::Icon::File(path) => Icon::File(source.dir.join(path)),
            }
        }
        None if matches!(action, Some(Action::Launch { .. })) => Icon::Target,
        None => Icon::None,
    })
}

/// 4桁の16進数の番号の文字。
pub fn glyph(code: &str) -> Option<char> {
    let glyph = char::from_u32(u32::from_str_radix(code, 16).ok()?)?;
    // Segoe Fluent Icons の文字は、Unicode の私用領域にある。
    ('\u{E000}'..='\u{F8FF}').contains(&glyph).then_some(glyph)
}

#[cfg(test)]
mod tests {
    use super::{
        super::{Colors, Fit, FontName, IconStyle, Look, Material, Metric, Paint, Picture, Rgb},
        *,
    };

    fn parse(text: &str) -> Result<Config, ConfigError> {
        super::parse(text, Path::new(r"C:\Skimado"))
    }

    /// エラーの行を数えられるように、短くまとめた正しい設定。
    const VALID: &str = r#"version = 1
[dock]
thickness = 240
[[pages]]
id = "main"
[[pages.tiles]]
widget = "button"
pos = [2, 1]
label = "A"
action = { type = "keys", keys = "Ctrl+M" }
"#;

    /// `VALID` の `from` を `to` に変えて読む。
    fn edited(from: &str, to: &str) -> Result<Config, ConfigError> {
        assert_eq!(VALID.matches(from).count(), 1, "{from}");
        parse(&VALID.replace(from, to))
    }

    #[test]
    fn every_item_is_read() {
        let text = r##"
            version = 1
            [monitor]
            select = { name = "14T-N72" }
            [dock]
            edge = "left"
            thickness = 200
            grid = { columns = 2, rows = 24 }
            [hotkeys]
            dashboard = "ctrl+alt+d"
            [swipe]
            pages = false
            dashboard = false
            wheel = false
            [look]
            colors = "white"
            tile = "#fafafa"
            accent = "#2dD4bf"
            font = "BIZ UDPゴシック"
            icons = "plate"
            material = "soft"
            radius = 0
            gap = 24
            smooth = false
            [plugins]
            amazon_music = true
            assistant = true

            [[pages]]
            id = "main"
            [[pages.tiles]]
            widget = "button"
            pos = [1, 23]
            span = [2, 2]
            label = "メモ帳"
            action = { type = "launch", path = 'C:\Windows\System32\notepad.exe', args = ["a b", "c"] }
            [[pages.tiles]]
            widget = "button"
            pos = [2, 22]
            label = "配信"
            icon = { glyph = "E7C3" }
            action = { type = "page", to = "stream" }

            [[pages]]
            id = "stream"
            grid = { columns = 1, rows = 3 }
            [[pages.tiles]]
            widget = "button"
            pos = [1, 1]
            label = "消音"
            icon = { file = 'C:\icons\mute.png' }
            action = { type = "keys", keys = "Ctrl+Shift+M" }
            [[pages.tiles]]
            widget = "button"
            pos = [1, 2]
            label = "戻る"
            action = { type = "page", to = "main" }
            [[pages.tiles]]
            widget = "media"
            pos = [1, 3]
            artwork = false
            accent = "#112233"
            background = "#445566"
            text = "#778899"

            [dashboard]
            animation = "bounce"
            grid = { columns = 4, rows = 3 }
            [[dashboard.pages]]
            id = "main"
            [[dashboard.pages.tiles]]
            widget = "button"
            pos = [4, 3]
            label = "閉じる"
            action = { type = "dashboard" }
            [[dashboard.pages]]
            id = "wide"
            grid = { columns = 24, rows = 24 }
        "##;
        let place = |[column, row]: [u8; 2], [width, height]: [u8; 2]| Place {
            column,
            row,
            width,
            height,
        };
        let tile = |pos, span, label: &str, icon, action| {
            let button = Button {
                label: label.into(),
                icon,
                action: Some(action),
            };
            Tile::new(place(pos, span), Widget::Button(button))
        };
        let expected = Config {
            calendars: Arc::new(Vec::new()),
            monitor: MonitorSelector::Name("14T-N72".into()),
            dock: DockConfig {
                edge: Edge::Left,
                thickness: 200,
            },
            pages: Arc::new(Pages {
                first: Page {
                    id: "main".into(),
                    grid: Grid {
                        columns: 2,
                        rows: 24,
                    },
                    tiles: vec![
                        tile(
                            [1, 23],
                            [2, 2],
                            "メモ帳",
                            Icon::Target,
                            Action::Launch {
                                path: r"C:\Windows\System32\notepad.exe".into(),
                                args: vec!["a b".into(), "c".into()],
                            },
                        ),
                        tile(
                            [2, 22],
                            [1, 1],
                            "配信",
                            Icon::Glyph('\u{E7C3}'),
                            Action::Page(PageId(1)),
                        ),
                    ],
                },
                rest: vec![Page {
                    id: "stream".into(),
                    grid: Grid {
                        columns: 1,
                        rows: 3,
                    },
                    tiles: vec![
                        tile(
                            [1, 1],
                            [1, 1],
                            "消音",
                            Icon::File(r"C:\icons\mute.png".into()),
                            Action::Keys(vec!["Ctrl+Shift+M".parse().unwrap()]),
                        ),
                        tile(
                            [1, 2],
                            [1, 1],
                            "戻る",
                            Icon::None,
                            Action::Page(PageId::default()),
                        ),
                        Tile {
                            place: place([1, 3], [1, 1]),
                            colors: TileColors {
                                accent: Some(Rgb(0x112233)),
                                background: Some(Rgb(0x445566)),
                                text: Some(Rgb(0x778899)),
                            },
                            widget: Widget::Media { artwork: false },
                        },
                    ],
                }],
            }),
            dashboard: Some(Dashboard {
                pages: Arc::new(Pages {
                    first: Page {
                        id: "main".into(),
                        grid: Grid {
                            columns: 4,
                            rows: 3,
                        },
                        tiles: vec![tile(
                            [4, 3],
                            [1, 1],
                            "閉じる",
                            Icon::None,
                            Action::Dashboard,
                        )],
                    },
                    rest: vec![Page {
                        id: "wide".into(),
                        grid: Grid {
                            columns: 24,
                            rows: 24,
                        },
                        tiles: Vec::new(),
                    }],
                }),
                hotkey: Some("Ctrl+Alt+D".parse().unwrap()),
                animation: Animation::Bounce,
            }),
            swipe: Swipe {
                pages: false,
                dashboard: false,
                wheel: false,
            },
            look: Look {
                colors: Colors::White,
                background: None,
                tile: Some(Rgb(0xfafafa)),
                text: None,
                accent: Some(Rgb(0x2dd4bf)),
                font: FontName::new("BIZ UDPゴシック"),
                icons: IconStyle::Plate,
                material: Material::Soft,
                radius: 0,
                gap: 24,
                smooth: false,
            },
            plugins: vec![Plugin::AmazonMusic],
            assistant: true,
        };
        assert_eq!(parse(text), Ok(expected));
    }

    #[test]
    fn omitted_items_take_the_defaults() {
        let expected = Config {
            pages: Arc::new(Pages {
                first: Page {
                    id: "main".into(),
                    ..Page::default()
                },
                rest: Vec::new(),
            }),
            ..Config::default()
        };
        assert_eq!(parse("version = 1\n[[pages]]\nid = \"main\""), Ok(expected));
    }

    #[test]
    fn page_numbers_lead_to_their_pages() {
        let config = edited("[[pages]]", "[[pages]]\nid = \"empty\"\n[[pages]]").unwrap();
        let tiles = |id| config.pages.get(PageId(id)).tiles.len();
        assert_eq!((tiles(0), tiles(1)), (0, 1));
        assert_eq!(tiles(2), 0, "もうないページは、最初のページになる");
        assert_eq!(
            [0, 1, 2].map(|index| config.pages.id(index).index()),
            [0, 1, 0]
        );
    }

    #[test]
    fn thickness_must_give_every_cell_across_the_dock_64_px() {
        for (thickness, dock, page, ok) in [
            (172, "", "", true),
            (171, "", "", false),
            (324, "grid = { columns = 2, rows = 4 }", "", true),
            (323, "grid = { columns = 2, rows = 4 }", "", false),
            // [dock] の grid を使うページがなければ、ページの grid だけで決まる。
            (96, "", "grid = { columns = 12, rows = 1 }", true),
            (240, "", "grid = { columns = 12, rows = 3 }", false),
            // 左右の辺では、行ではなく列が厚さの方向に並ぶ。
            (
                172,
                "edge = \"left\"\ngrid = { columns = 2, rows = 24 }",
                "",
                true,
            ),
            (
                171,
                "edge = \"right\"\ngrid = { columns = 2, rows = 24 }",
                "",
                false,
            ),
        ] {
            let text = format!(
                "version = 1\n[dock]\nthickness = {thickness}\n{dock}\n[[pages]]\nid = \"main\"\n{page}"
            );
            let result = parse(&text);
            assert_eq!(result.is_ok(), ok, "{text}\n{result:?}");
        }
    }

    #[test]
    fn thickness_must_also_hold_the_gaps_between_the_cells() {
        for (gap, thickness) in [(4, 164), (12, 172), (24, 184)] {
            let read = |thickness| {
                parse(&format!(
                    "version = 1\n[dock]\nthickness = {thickness}\n[look]\ngap = {gap}\n\
                     [[pages]]\nid = \"main\""
                ))
            };
            assert!(read(thickness).is_ok(), "{gap}");
            let error = read(thickness - 1).unwrap_err();
            assert_eq!(error.line, Some(3), "{error}");
            let least = format!("thickness を {thickness} 以上");
            assert!(error.message.contains(&least), "{error}");
        }
    }

    #[test]
    fn each_item_of_the_look_may_be_omitted() {
        let read = |line: &str| parse(&format!("{VALID}[look]\n{line}")).unwrap().look;
        let default = Look::default();
        assert_eq!(read(""), default);
        for colors in Colors::ALL {
            let look = read(&format!("colors = \"{}\"", colors.key()));
            assert_eq!(look, default.preset(colors));
        }
        for paint in Paint::ALL {
            let look = read(&format!("{} = \"#010203\"", paint.key()));
            assert_eq!(look, default.painted(paint, Some(Rgb(0x010203))));
        }
        // 角の丸みを省くと、配色に合うもの。
        assert_eq!(read("colors = \"paper\"").radius, 4);
        assert_eq!(read("colors = \"paper\"\nradius = 9").radius, 9);
        assert_eq!(read("radius = 24").radius, 24);
        // 質感も同じ。
        assert_eq!(read("colors = \"night\"").material, Material::Glass);
        let flat = read("colors = \"night\"\nmaterial = \"flat\"");
        assert_eq!(flat.material, Material::Flat);
        assert_eq!(read("gap = 4").gap, 4);
        assert!(!read("smooth = false").smooth);
    }

    #[test]
    fn mistakes_in_the_look_are_reported_with_their_line() {
        for (line, part) in [
            ("colors = \"red\"", "red"),
            ("color = \"gray\"", "color"),
            ("accent = \"5B9DFF\"", "\"5B9DFF\""),
            ("accent = \"#5B9DF\"", "6桁"),
            ("accent = \"#5B9DFF00\"", "6桁"),
            ("accent = \"#5B9DFG\"", "16進数"),
            ("accent = \"#+B9DFF\"", "16進数"),
            ("accent = \"#青色\"", "16進数"),
            ("accent = \"\"", "#5B9DFF"),
            ("tile = \"white\"", "tile は"),
            ("font = \" \"", "font は"),
            ("icons = \"round\"", "round"),
            ("material = \"wood\"", "wood"),
            ("radius = 25", "0 から 24"),
            ("radius = -1", ""),
            ("radius = 8.5", ""),
            ("gap = 3", "4 から 24"),
            ("gap = 25", "4 から 24"),
        ] {
            let error = parse(&format!("{VALID}[look]\n{line}")).expect_err(line);
            assert_eq!(error.line, Some(12), "{line}: {error}");
            assert!(error.message.contains(part), "{line}: {error}");
        }
    }

    #[test]
    fn mistakes_are_reported_with_their_line_and_how_to_fix_them() {
        const OTHER_TILE: &str = r#"
[[pages.tiles]]
widget = "button"
pos = [1, 1]
span = [2, 2]
label = "B"
action = { type = "page", to = "main" }
"#;
        let overlapping = format!("{{ type = \"keys\", keys = \"F5\" }}{OTHER_TILE}");
        for (from, to, line, part) in [
            ("version = 1", "version = 2", 1, "version は 1"),
            ("thickness = 240", "thickness = 100", 3, "172 以上"),
            ("thickness = 240", "\nedge = \"left\"", 4, "932 以上"),
            (
                "id = \"main\"",
                "id = \"main\"\ngrid = { columns = 1, rows = 4 }",
                6,
                "324 以上",
            ),
            (
                "thickness = 240",
                "grid = { columns = 25, rows = 2 }",
                3,
                "1 から 24",
            ),
            (
                "thickness = 240",
                "grid = { columns = 12, rows = 0 }",
                3,
                "1 から 24",
            ),
            ("pos = [2, 1]", "pos = [2, 0]", 8, "1 から数えます"),
            ("pos = [2, 1]", "pos = [2, 1, 1]", 8, "2つ"),
            ("pos = [2, 1]", "pos = [2, 1]\nspan = [0, 1]", 9, "1 以上"),
            ("pos = [2, 1]", "pos = [2, 1]\nspan = [1]", 9, "2つ"),
            ("pos = [2, 1]", "pos = [13, 1]", 8, "「A」"),
            (
                "pos = [2, 1]",
                "pos = [2, 1]\nspan = [1, 3]",
                8,
                "12 列 2 行",
            ),
            (
                "{ type = \"keys\", keys = \"Ctrl+M\" }",
                &overlapping,
                13,
                "「B」が、8 行目の「A」",
            ),
            (
                "[[pages.tiles]]",
                "[[pages]]\nid = \"main\"\n[[pages.tiles]]",
                7,
                "5 行目",
            ),
            (
                "{ type = \"keys\", keys = \"Ctrl+M\" }",
                "{ type = \"page\", to = \"nai\" }",
                10,
                "「nai」",
            ),
            ("Ctrl+M", "Ctl+M", 10, "「Ctl」"),
            (
                "label = \"A\"",
                "label = \"A\"\nicon = { glyph = \"E14\" }",
                10,
                "\"E14\"",
            ),
            (
                "label = \"A\"",
                "label = \"A\"\nicon = { file = '' }",
                10,
                "file が空",
            ),
            (
                "{ type = \"keys\", keys = \"Ctrl+M\" }",
                "{ type = \"launch\", path = ' ' }",
                10,
                "path が空",
            ),
            ("label = \"A\"", "lable = \"A\"", 9, "lable"),
            ("label = \"A\"\n", "", 7, "label が必要"),
            ("\"button\"", "\"media\"", 9, "label は button"),
            ("label = \"A\"", "label = \"A", 9, ""),
        ] {
            let error = edited(from, to).expect_err(to);
            assert_eq!(error.line, Some(line), "{to}: {error}");
            assert!(error.message.contains(part), "{to}: {error}");
        }
    }

    #[test]
    fn keys_are_one_or_several() {
        let read = |keys: &str| {
            let action = format!("action = {{ type = \"keys\", keys = {keys} }}\n");
            let text = format!("{}label = \"\"\n{action}", single("button"));
            parse(&text).map(
                |config| match &config.pages.get(config.pages.id(0)).tiles[0].widget {
                    Widget::Button(Button {
                        action: Some(Action::Keys(chords)),
                        ..
                    }) => chords.iter().map(KeyChord::to_string).collect::<Vec<_>>(),
                    other => panic!("{other:?}"),
                },
            )
        };
        assert_eq!(read("\"ctrl+k\"").unwrap(), ["Ctrl+K"]);
        assert_eq!(
            read("[\"Ctrl+K\", \"s\", \"S\"]").unwrap(),
            ["Ctrl+K", "S", "S"]
        );
        for (keys, reason) in [
            ("[]", "keys が空です"),
            (
                "[\"A\", \"Hyper\"]",
                "「Hyper」は、使えるキーではありません",
            ),
            ("5", "[\"Ctrl+K\", \"Ctrl+S\"] のように"),
        ] {
            let error = read(keys).unwrap_err().to_string();
            assert!(error.contains(reason), "{error}");
        }
    }

    #[test]
    fn button_without_an_action_does_nothing() {
        let icon = |line: &str| {
            let text = format!("{}label = \"\"\n{line}", single("button"));
            let config = parse(&text).unwrap();
            match &config.pages.get(config.pages.id(0)).tiles[0].widget {
                Widget::Button(Button {
                    icon, action: None, ..
                }) => format!("{icon:?}"),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(icon(""), "None");
        assert_eq!(icon("icon = { glyph = \"E768\" }"), "Glyph('\\u{e768}')");
        assert!(icon("icon = { file = 'a.png' }").contains("a.png"));
    }

    /// `widget` のタイルが1つだけの設定。続けて書いた行は、8行目になる。
    fn single(widget: &str) -> String {
        format!(
            "version = 1\n[[pages]]\nid = \"main\"\n[[pages.tiles]]\n\
             widget = \"{widget}\"\npos = [8, 1]\nspan = [5, 2]\n"
        )
    }

    #[test]
    fn only_buttons_take_a_label_an_icon_and_an_action() {
        for widget in ["media", "clock", "calendar", "system"] {
            let text = single(widget);
            assert!(parse(&text).is_ok(), "{widget}");
            for extra in [
                "label = \"A\"",
                "icon = { glyph = \"E768\" }",
                "action = { type = \"page\", to = \"main\" }",
            ] {
                let key = extra.split(' ').next().unwrap();
                let error = parse(&format!("{text}{extra}")).unwrap_err();
                assert_eq!(error.line, Some(8), "{error}");
                assert!(error.message.starts_with(key), "{error}");
                assert!(error.message.contains(&format!("{widget} から")), "{error}");
            }
            let error = parse(&text.replace("[8, 1]", "[9, 1]")).unwrap_err();
            assert!(error.message.contains(&format!("「{widget}」")), "{error}");
        }
    }

    #[test]
    fn system_shows_the_chosen_items_in_the_written_order() {
        use Metric::{Cpu, Disk, Gpu, Memory, Network, Vram};
        let shown = |line: &str| {
            let config = parse(&format!("{}{line}", single("system"))).unwrap();
            let [tile] = &config.pages.get(PageId::default()).tiles[..] else {
                panic!("タイルは1つ");
            };
            match &tile.widget {
                Widget::View(View::System(metrics)) => metrics.clone(),
                widget => panic!("{widget:?}"),
            }
        };
        assert_eq!(shown(""), [Cpu, Gpu, Memory, Vram]);
        assert_eq!(
            shown("show = [\"network\", \"disk:d\", \"disk:E\", \"cpu\"]"),
            [Network, Disk('D'), Disk('E'), Cpu]
        );
        // "disk" は、Windows のあるドライブ。この試験を動かすドライブと同じとは限らない。
        assert!(matches!(shown("show = [\"disk\"]")[..], [Disk('A'..='Z')]));
    }

    #[test]
    fn mistakes_in_show_are_reported_with_their_line() {
        for (widget, line, at, part) in [
            ("system", "show = []", 8, "show が空"),
            (
                "system",
                "show = [\"cpu\",\n\"gpu\",\n\"cpu\"]",
                10,
                "「cpu」",
            ),
            (
                "system",
                "show = [\"disk:D\",\n\"disk:d\"]",
                9,
                "「disk:d」",
            ),
            ("system", "show = [\"cpu\",\n\"fan\"]", 9, "「fan」"),
            ("system", "show = [\"disk:\"]", 8, "「disk:」"),
            ("system", "show = [\"disk:CC\"]", 8, "「disk:CC」"),
            ("system", "show = [\"disk:1\"]", 8, "disk:D のように"),
            ("system", "show = \"cpu\"", 8, ""),
            ("clock", "show = [\"cpu\"]", 8, "show は system"),
            ("media", "show = []", 8, "show は system"),
        ] {
            let error = parse(&format!("{}{line}", single(widget))).expect_err(line);
            assert_eq!(error.line, Some(at), "{line}: {error}");
            assert!(error.message.contains(part), "{line}: {error}");
        }
        let error = edited("label = \"A\"", "label = \"A\"\nshow = [\"cpu\"]").unwrap_err();
        assert_eq!(error.line, Some(10), "{error}");
        assert!(error.message.contains("button から"), "{error}");
    }

    /// `single` に `line` を足して読んだ、ただ1枚のタイル。
    fn only_tile(widget: &str, line: &str) -> Tile {
        let mut config = parse(&format!("{}{line}", single(widget))).unwrap();
        let pages = Arc::get_mut(&mut config.pages).unwrap();
        pages.first.tiles.remove(0)
    }

    #[test]
    fn items_of_a_widget_may_be_omitted() {
        for (widget, line, expected) in [
            ("media", "", Widget::Media { artwork: true }),
            ("media", "artwork = false", Widget::Media { artwork: false }),
            ("volume", "", Widget::Volume),
            ("microphone", "", Widget::Microphone),
            ("brightness", "", Widget::Brightness),
            ("timer", "", Widget::Timer(vec![3, 5, 10, 25])),
            ("timer", "minutes = [90, 1]", Widget::Timer(vec![90, 1])),
            (
                "picture",
                "",
                Widget::Picture(Picture {
                    path: None,
                    fit: Fit::Cover,
                    align: [50, 50],
                    every: 600,
                    shuffle: false,
                }),
            ),
            (
                "picture",
                "path = '絵'\nfit = \"repeat\"\nalign = [0, 100]\nevery = 60\nshuffle = true",
                Widget::Picture(Picture {
                    path: Some(r"C:\Skimado\絵".into()),
                    fit: Fit::Repeat,
                    align: [0, 100],
                    every: 3600,
                    shuffle: true,
                }),
            ),
            (
                "picture",
                "every = 0.5",
                Widget::Picture(Picture {
                    path: None,
                    fit: Fit::Cover,
                    align: [50, 50],
                    every: 30,
                    shuffle: false,
                }),
            ),
            (
                "clock",
                "",
                Widget::View(View::Clock {
                    date: true,
                    seconds: false,
                }),
            ),
            (
                "clock",
                "date = false\nseconds = true",
                Widget::View(View::Clock {
                    date: false,
                    seconds: true,
                }),
            ),
            (
                "calendar",
                "",
                Widget::View(View::Calendar {
                    holidays: true,
                    events: true,
                }),
            ),
            (
                "calendar",
                "holidays = false",
                Widget::View(View::Calendar {
                    holidays: false,
                    events: true,
                }),
            ),
        ] {
            assert_eq!(only_tile(widget, line).widget, expected, "{widget} {line}");
        }
    }

    #[test]
    fn every_kind_of_tile_takes_its_own_colors() {
        for widget in ["media", "clock", "calendar", "system"] {
            assert_eq!(only_tile(widget, "").colors, TileColors::default());
            let colors = only_tile(widget, "background = \"#abcdef\"").colors;
            let expected = TileColors {
                background: Some(Rgb(0xabcdef)),
                ..TileColors::default()
            };
            assert_eq!(colors, expected);
        }
        let button = edited("label = \"A\"", "label = \"A\"\ntext = \"#000000\"").unwrap();
        let tile = &button.pages.get(PageId::default()).tiles[0];
        assert_eq!(tile.colors.text, Some(Rgb(0)));
    }

    #[test]
    fn mistakes_in_the_items_of_a_tile_are_reported_with_their_line() {
        for (widget, line, part) in [
            ("clock", "holidays = true", "holidays は calendar"),
            ("clock", "artwork = true", "artwork は media"),
            ("clock", "date = 1", ""),
            ("media", "seconds = true", "seconds は clock"),
            ("calendar", "date = false", "date は clock"),
            ("system", "artwork = false", "artwork は media"),
            ("calendar", "accent = \"5B9DFF\"", "accent は、\"#5B9DFF\""),
            ("media", "background = \"#12\"", "background は、"),
            ("system", "text = \"white\"", "text は、"),
            ("clock", "radius = 8", "radius"),
            ("clock", "every = 5", "every は picture"),
            ("picture", "every = 0", "every は 0.5 から"),
            ("picture", "every = 0.4", "every は 0.5 から"),
            ("picture", "every = 1441", "every は 0.5 から"),
            ("picture", "every = nan", "every は 0.5 から"),
            ("picture", "path = \" \"", "path が空です"),
            ("picture", "align = [50, 101]", "align は [左右"),
            ("picture", "align = [50]", "align は [左右"),
            ("clock", "align = [50, 50]", "align は picture"),
            ("picture", "fit = \"fill\"", "cover、contain、repeat"),
        ] {
            let error = parse(&format!("{}{line}", single(widget))).expect_err(line);
            assert_eq!(error.line, Some(8), "{line}: {error}");
            assert!(error.message.contains(part), "{line}: {error}");
        }
    }

    #[test]
    fn media_is_found_on_any_page() {
        let media = "[[pages]]\nid = \"music\"\n[[pages.tiles]]\nwidget = \"media\"\npos = [1, 1]";
        assert!(!parse(VALID).unwrap().has_media());
        assert!(parse(&format!("{VALID}{media}")).unwrap().has_media());
        assert!(parse(&format!("{VALID}{BOARD}")).unwrap().has_media());
    }

    /// `VALID` に、同じ名前のページを持つダッシュボードを足す。
    const BOARD: &str = r#"
[[dashboard.pages]]
id = "main"
[[dashboard.pages.tiles]]
widget = "media"
pos = [1, 1]
"#;

    #[test]
    fn dashboard_pages_take_12_columns_and_6_rows_by_default() {
        let config = parse(&format!("{VALID}{BOARD}")).unwrap();
        let dashboard = config.dashboard.unwrap();
        let grid = dashboard.pages.get(PageId::default()).grid;
        assert_eq!((grid.columns, grid.rows), (12, 6));
        assert_eq!(dashboard.hotkey, None);
    }

    #[test]
    fn dashboard_slides_unless_another_animation_is_chosen() {
        let read = |line: &str| parse(&format!("{VALID}[dashboard]\n{line}{BOARD}"));
        for (line, animation) in [
            ("", Animation::Slide),
            ("animation = \"slide\"", Animation::Slide),
            ("animation = \"bounce\"", Animation::Bounce),
            ("animation = \"none\"", Animation::None),
        ] {
            let dashboard = read(line).unwrap().dashboard.unwrap();
            assert_eq!(dashboard.animation, animation, "{line}");
        }
        let error = read("animation = \"fade\"").unwrap_err();
        assert_eq!(error.line, Some(12), "{error}");
        assert!(error.message.contains("fade"), "{error}");
    }

    #[test]
    fn each_swipe_works_unless_it_is_turned_off() {
        let read = |lines: &str| parse(&format!("{VALID}{lines}{BOARD}"));
        for (lines, [pages, dashboard, wheel]) in [
            ("", [true, true, true]),
            ("[swipe]", [true, true, true]),
            ("[swipe]\npages = false", [false, true, true]),
            ("[swipe]\ndashboard = false", [true, false, true]),
            ("[swipe]\nwheel = false", [true, true, false]),
            (
                "[swipe]\npages = false\ndashboard = true",
                [false, true, true],
            ),
        ] {
            let expected = Swipe {
                pages,
                dashboard,
                wheel,
            };
            assert_eq!(read(lines).unwrap().swipe, expected, "{lines}");
        }
        for (line, part) in [("page = true", "page"), ("pages = \"on\"", "on")] {
            let error = read(&format!("[swipe]\n{line}")).unwrap_err();
            assert_eq!(error.line, Some(12), "{error}");
            assert!(error.message.contains(part), "{error}");
        }
    }

    #[test]
    fn plugins_stay_off_until_they_are_turned_on() {
        let read = |lines: &str| parse(&format!("{VALID}{lines}"));
        for (lines, expected) in [
            ("", &[][..]),
            ("[plugins]", &[]),
            ("[plugins]\namazon_music = false", &[]),
            ("[plugins]\namazon_music = true", &[Plugin::AmazonMusic]),
        ] {
            assert_eq!(read(lines).unwrap().plugins, expected, "{lines}");
        }
        let all = [
            Plugin::AmazonMusic,
            Plugin::ClaudeCode,
            Plugin::Codex,
            Plugin::Orca,
            Plugin::T3Code,
        ];
        let lines = all.map(|plugin| format!("{} = true\n", plugin.key()));
        let every = format!("[plugins]\n{}", lines.concat());
        assert_eq!(read(&every).unwrap().plugins, all);
        let error = read("[plugins]\nother = true").unwrap_err();
        assert!(error.message.contains("other"), "{error}");
    }

    #[test]
    fn pages_of_the_dock_and_the_dashboard_do_not_lead_to_each_other() {
        let button = |to: &str| {
            format!(
                "[[dashboard.pages.tiles]]\nwidget = \"button\"\npos = [2, 1]\nlabel = \"\"\n\
                 action = {{ type = \"page\", to = \"{to}\" }}\n"
            )
        };
        let other = "[[dashboard.pages]]\nid = \"other\"\n";
        let text = |to| format!("{VALID}{BOARD}{}{other}", button(to));
        assert!(parse(&text("other")).is_ok());
        let dock_only = text("dock").replacen("id = \"main\"", "id = \"dock\"", 1);
        let error = parse(&dock_only).unwrap_err();
        assert!(error.message.contains("「dock」"), "{error}");
        let board_only = text("other").replace("keys = \"Ctrl+M\"", "to = \"other\"");
        let board_only = board_only.replace("type = \"keys\"", "type = \"page\"");
        let error = parse(&board_only).unwrap_err();
        assert_eq!(error.line, Some(10), "{error}");
        assert!(error.message.contains("「other」"), "{error}");
    }

    #[test]
    fn dashboard_cannot_be_opened_without_its_pages() {
        let keys = "{ type = \"keys\", keys = \"Ctrl+M\" }";
        let button = VALID.replace(keys, "{ type = \"dashboard\" }");
        let hotkey = VALID.replace("[dock]", "[hotkeys]\ndashboard = \"Ctrl+Alt+D\"\n[dock]");
        for (text, line) in [(button, 10), (hotkey, 3)] {
            let error = parse(&text).unwrap_err();
            assert_eq!(error.line, Some(line), "{error}");
            assert!(error.message.contains("[[dashboard.pages]]"), "{error}");
            assert!(parse(&format!("{text}{BOARD}")).is_ok());
        }
        let extra = VALID.replace(keys, "{ type = \"dashboard\", to = \"main\" }");
        let error = parse(&format!("{extra}{BOARD}")).unwrap_err();
        assert!(error.message.contains("to"), "知らないキー: {error}");
    }

    #[test]
    fn hotkey_must_not_take_a_key_used_for_typing() {
        let read = |hotkey: &str| {
            parse(&format!(
                "version = 1\n[hotkeys]\ndashboard = \"{hotkey}\"\n[[pages]]\nid = \"main\"\n{BOARD}"
            ))
        };
        for hotkey in [
            "Ctrl+D",
            "Alt+Space",
            "Win+0",
            "Ctrl+Shift+Alt+Win+M",
            "F1",
            "Shift+F24",
            "Ctrl+Alt+F12",
        ] {
            let chord = read(hotkey).unwrap().dashboard.unwrap().hotkey;
            assert_eq!(chord, Some(hotkey.parse().unwrap()));
        }
        for (hotkey, part) in [
            ("D", "「D」"),
            ("shift+d", "「Shift+D」"),
            ("Enter", "F1〜F24"),
            ("PlayPause", "F1〜F24"),
            ("F12", "デバッガー"),
            ("Shift+F12", "デバッガー"),
            ("Ctl+D", "「Ctl」"),
        ] {
            let error = read(hotkey).expect_err(hotkey);
            assert_eq!(error.line, Some(3), "{error}");
            assert!(error.message.contains(part), "{error}");
        }
    }

    #[test]
    fn dashboard_grid_may_be_as_fine_as_24_by_24() {
        let text = |columns| {
            format!("{VALID}[dashboard]\ngrid = {{ columns = {columns}, rows = 24 }}{BOARD}")
        };
        assert!(parse(&text(24)).is_ok());
        let error = parse(&text(25)).unwrap_err();
        assert_eq!(error.line, Some(12), "{error}");
    }

    #[test]
    fn at_least_one_page_is_required() {
        let error = parse("version = 1").unwrap_err();
        assert!(error.message.contains("[[pages]]"), "{error}");
    }
}
