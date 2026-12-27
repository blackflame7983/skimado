//! AI エージェントのタイルの並べ方。描くのは `src/ui/agents.rs`。

use std::{
    ops::Range,
    time::{Duration, SystemTime},
};

use gpui::{Bounds, Pixels, Point, Rgba, Size, point, px, size};

use super::part::{self, Align, LOW, MIN_TEXT, Part};
use crate::{
    plugin::agents::{Agent, AgentState},
    theme::{self, Theme},
};

/// 行の高さの下限と上限。行の間も含めると、下限でも指で狙える。
const MIN_ROW: Pixels = px(52.);
const MAX_ROW: Pixels = px(68.);
const ROW_GAP: Pixels = px(6.);
/// 題名を書ける、中身の幅の下限。これより狭ければ、数だけを出す。
const NARROW: Pixels = px(190.);
/// 状態を右に分けて書ける、行の幅の下限。
const WIDE: Pixels = px(320.);
/// 先があるときに、右端に出す印の幅と、行との間。
const MARK: Pixels = px(3.);
const MARK_GAP: Pixels = px(7.);
/// 待っている行に敷く色の濃さ。
const TINT: f32 = 0.22;
/// 重ねた印のまわりの、すき間。
const RING: Pixels = px(1.5);

/// 終わってからこれだけたったら、控えめに書く。
const OLD: Duration = Duration::from_secs(60 * 60);

/// まだ何も出せないときの文。狭いタイルでは、後ろのものを使う。
pub const OFF: [&str; 3] = [
    "押して、設定の「追加機能」で製品をオンにする",
    "押して設定する",
    "オフです",
];
pub const LOADING: [&str; 2] = ["読み込んでいます", "…"];
pub const NONE: [&str; 2] = ["動いているエージェントはありません", "なし"];
pub const FAILED: [&str; 2] = ["エージェントの状態を読めません", "読めません"];

/// 中身の並べ方。
#[derive(Debug, PartialEq)]
pub enum Layout {
    /// 狭いタイル。いちばん急ぐ状態の、数だけを出す。
    Count,
    Rows(Rows),
}

/// 縦に並ぶ行。入らない分は、指で送る。
#[derive(Debug, PartialEq)]
pub struct Rows {
    /// 行の見える所。タイルの左上から数える。
    pub area: Bounds<Pixels>,
    /// 1行の大きさ。
    row: Size<Pixels>,
    count: usize,
    /// 一度に見える行の数。
    visible: usize,
}

impl Layout {
    /// `count` 行を、大きさが `tile` のタイルに並べる。
    pub fn fit(tile: Size<Pixels>, count: usize, theme: &Theme) -> Self {
        let inner = part::inner(tile, theme);
        let Size { width, height } = inner.size;
        if width < NARROW || height < MIN_ROW {
            return Self::Count;
        }
        let fitting = |row: Pixels| ((height + ROW_GAP) / (row + ROW_GAP)).floor() as usize;
        // 少なければ、空いた所を使って、行を高くする。
        let visible = fitting(MIN_ROW).min(fitting(MAX_ROW).max(count)).max(1);
        let gaps = |rows: usize| ROW_GAP * (rows - 1) as f32;
        let row = ((height - gaps(visible)) / visible as f32).min(MAX_ROW);
        let filled = count.clamp(1, visible);
        let used = row * filled as f32 + gaps(filled);
        let mark = match count > visible {
            true => MARK + MARK_GAP,
            false => Pixels::ZERO,
        };
        let top = match height > LOW {
            true => Pixels::ZERO,
            false => (height - used) / 2.,
        };
        Self::Rows(Rows {
            area: Bounds::new(inner.origin + point(Pixels::ZERO, top), size(width, used)),
            row: size(width - mark, row),
            count,
            visible,
        })
    }
}

impl Rows {
    /// 一度に見える行の数。
    pub fn visible(&self) -> usize {
        self.visible
    }

    /// 状態を、右に分けて書けるか。
    pub fn is_wide(&self) -> bool {
        self.row.width >= WIDE
    }

    /// 次の行までの長さ。
    pub fn step(&self) -> Pixels {
        self.row.height + ROW_GAP
    }

    /// いちばん先まで送ったときに、上に来る行。送らなくても全部見えていれば 0。
    pub fn last(&self) -> usize {
        self.count.saturating_sub(self.visible)
    }

    /// `scroll` 行だけ送ったときの、`index` の行。見える所の左上から数える。
    pub fn row(&self, index: usize, scroll: f32) -> Bounds<Pixels> {
        let top = self.step() * (index as f32 - scroll);
        Bounds::new(point(Pixels::ZERO, top), self.row)
    }

    /// `scroll` 行だけ送ったときに、少しでも見える行。
    pub fn shown(&self, scroll: f32) -> Range<usize> {
        let first = scroll.floor().max(0.) as usize;
        let end = (scroll + self.visible as f32).ceil().max(0.) as usize;
        first.min(self.count)..end.min(self.count)
    }

    /// タイルの中の `position` にある行。
    pub fn at(&self, position: Point<Pixels>, scroll: f32) -> Option<usize> {
        if !self.area.contains(&position) {
            return None;
        }
        let position = position - self.area.origin;
        let mut shown = self.shown(scroll);
        shown.find(|&index| self.row(index, scroll).contains(&position))
    }

    /// 先があるときに出す、今の場所の印。見える所の左上から数える。
    pub fn mark(&self, scroll: f32, theme: &Theme) -> Option<Part> {
        if self.last() == 0 {
            return None;
        }
        let whole = self.area.size.height;
        let length = whole * (self.visible as f32 / self.count as f32);
        let top = (whole - length) * (scroll / self.last() as f32).clamp(0., 1.);
        let place = Bounds::new(point(self.area.size.width - MARK, top), size(MARK, length));
        Some(Part::fill(place, theme.faint))
    }
}

/// 1行の出し方。
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// 最後の返答を書くか。
    pub replies: bool,
}

/// 行の左に置く、アプリか製品の印。
pub struct Mark<'a> {
    pub name: &'a str,
    pub place: Bounds<Pixels>,
    /// 下の印と見分けられるように、先に敷くもの。
    pub ring: Option<Part>,
}

/// 大きさが `row` の行に置く印。先のものから描く。
///
/// Orca のように、いろいろな製品を動かすアプリの中なら、アプリの印の右下に、製品の印を重ねる。
pub fn marks<'a>(agent: &'a Agent, row: Size<Pixels>, theme: &Theme) -> Vec<Mark<'a>> {
    let place = mark_in(row);
    let Some(app) = agent.app() else {
        return vec![Mark {
            name: &agent.product,
            place,
            ring: None,
        }];
    };
    let side = (place.size.width * 0.54).round();
    let corner = place.bottom_right() - point(side, side) * 0.7;
    let small = Bounds::new(corner, size(side, side));
    vec![
        Mark {
            name: app,
            place,
            ring: None,
        },
        Mark {
            name: &agent.product,
            place: small,
            ring: Some(Part::plate(
                small.dilate(RING),
                match theme.is_clear {
                    // 地が1色ではないので、板の色に近いもので縁取る。
                    true => theme.usual_ground(),
                    false => ground(agent, theme),
                },
                side * 0.3,
            )),
        },
    ]
}

/// 行の地の色。人を待っている行だけ、色を敷く。
fn ground(agent: &Agent, theme: &Theme) -> Rgba {
    match agent.state {
        AgentState::Waiting => theme.tinted(theme.warning, TINT),
        _ => theme.tile,
    }
}

/// 大きさが `row` の行の、大きい印を置く所。
fn mark_in(row: Size<Pixels>) -> Bounds<Pixels> {
    let side = row.height * 0.52;
    let corner = point(row.height * 0.14, (row.height - side) / 2.);
    Bounds::new(corner, size(side, side))
}

/// アイコンの代わりに `place` に置く、`name` の頭文字。
pub fn initial(name: &str, place: Bounds<Pixels>, theme: &Theme) -> [Part; 2] {
    let (letter, color) = theme::mark(name);
    let side = place.size.width;
    let letter = Part::text(
        place,
        Align::Center,
        letter,
        side * 0.5,
        gpui::rgb(0xffffff),
    );
    [
        Part::plate(place, color, side * 0.22),
        letter.weight(theme.heavy),
    ]
}

/// 1行の中身。行の左上から数える。
pub fn row_parts(
    agent: &Agent,
    row: Size<Pixels>,
    now: SystemTime,
    options: Options,
    theme: &Theme,
) -> Vec<Part> {
    let title = (row.height * 0.3).clamp(px(14.), px(19.));
    let small = (title * 0.8).max(MIN_TEXT);
    let pad = row.height * 0.14;
    let mut parts = Vec::new();
    if agent.state == AgentState::Waiting {
        let tint = Rgba {
            a: TINT,
            ..theme.warning
        };
        let whole = Bounds::new(Point::default(), row);
        parts.push(Part::plate(whole, tint, theme.inner_radius));
    }

    let halves = |left: Pixels, right: Pixels| {
        let line = title * 1.35 + small * 1.35;
        let top = (row.height - line) / 2.;
        let place =
            |top: Pixels, height: Pixels| Bounds::new(point(left, top), size(right - left, height));
        (
            place(top, title * 1.35),
            place(top + title * 1.35, small * 1.35),
        )
    };
    let left = mark_in(row).right() + pad * 1.3;
    let mut right = row.width - pad;
    let ground = ground(agent, theme);
    let muted = theme.readable_on(theme.muted, ground);
    let color = match agent.state {
        AgentState::Waiting => theme.warning,
        AgentState::Working => theme.accent,
        // 前に終わったものが、今動いているものより目立たないようにする。
        AgentState::Done if is_old(agent, now) => muted,
        AgentState::Done => theme.done,
    };
    let color = theme.readable_on(color, ground);
    let state = state(agent.state);
    let since = since(agent, now);
    let is_wide = row.width >= WIDE;
    if is_wide {
        // いちばん長いものに合わせて、行ごとに題名の幅が変わらないようにする。
        let width = theme
            .face
            .width("返答待ち", title * 0.92)
            .max(theme.face.width("59 分前", small));
        let (over, under) = halves(right - width, right);
        parts.push(Part::text(over, Align::Right, state, title * 0.92, color).weight(theme.strong));
        parts.extend(
            since
                .clone()
                .map(|since| Part::text(under, Align::Right, since, small, muted)),
        );
        right -= width + pad;
    }

    let (over, under) = halves(left, right);
    let width = right - left;
    let name = theme.face.clip(&agent.title, title, width);
    parts.push(Part::text(over, Align::Left, name, title, theme.text).weight(theme.strong));
    let (note, note_color) = match is_wide {
        // 場所と返答は、続けて書く。
        true if options.replies && !agent.said.is_empty() => {
            (format!("{}　{}", agent.place, agent.said), muted)
        }
        true => (agent.place.clone(), muted),
        false => {
            let words = [Some(state.to_owned()), since];
            let words: Vec<_> = words.into_iter().flatten().collect();
            (words.join(" ・ "), color)
        }
    };
    let note = theme.face.clip(&note, small, width);
    parts.push(Part::text(under, Align::Left, note, small, note_color));
    parts
}

/// 狭いタイルに出す、数とその名前。
pub fn count_parts(agents: &[Agent], tile: Size<Pixels>, theme: &Theme) -> Vec<Part> {
    let inner = part::inner(tile, theme);
    let count = |state| agents.iter().filter(|agent| agent.state == state).count();
    let (state, color) = match count(AgentState::Waiting) {
        0 => (AgentState::Working, theme.text),
        _ => (AgentState::Waiting, theme.readable(theme.warning)),
    };
    let Size { width, height } = inner.size;
    let label = (height * 0.18).min(width * 0.2).clamp(MIN_TEXT, px(20.));
    let number = (height - label * 1.35).min(width * 0.8).min(px(96.)) * 0.8;
    let used = number * 1.15 + label * 1.35;
    let top = inner.top() + (height - used) / 2.;
    let line =
        |top: Pixels, height: Pixels| Bounds::new(point(inner.left(), top), size(width, height));
    vec![
        Part::text(
            line(top, number * 1.15),
            Align::Center,
            count(state).to_string(),
            number,
            color,
        )
        .weight(theme.strong),
        Part::text(
            line(top + number * 1.15, label * 1.35),
            Align::Center,
            self::state(state),
            label,
            theme.muted,
        ),
    ]
}

fn state(state: AgentState) -> &'static str {
    match state {
        AgentState::Waiting => "返答待ち",
        AgentState::Working => "作業中",
        AgentState::Done => "完了",
    }
}

/// 今の状態になってから、しばらくたったか。
fn is_old(agent: &Agent, now: SystemTime) -> bool {
    let past = agent.since.and_then(|since| now.duration_since(since).ok());
    past.is_some_and(|past| past >= OLD)
}

/// 今の状態になってからの長さ。
fn since(agent: &Agent, now: SystemTime) -> Option<String> {
    let past = now.duration_since(agent.since?).unwrap_or_default();
    Some(match length(past) {
        None => "たった今".into(),
        Some(length) if agent.state == AgentState::Done => format!("{length}前"),
        Some(length) => length,
    })
}

/// 1分に満たなければ `None`。
fn length(past: Duration) -> Option<String> {
    let minutes = past.as_secs() / 60;
    match (minutes, minutes / 60) {
        (0, _) => None,
        (_, 0) => Some(format!("{minutes} 分")),
        (_, hours @ 1..24) => Some(format!("{hours} 時間")),
        (_, hours) => Some(format!("{} 日", hours / 24)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        plugin::agents::sample,
        widgets::part::{Shape, tests::themes},
    };

    fn rows(width: f32, height: f32, count: usize) -> Rows {
        match Layout::fit(size(px(width), px(height)), count, &Theme::default()) {
            Layout::Rows(rows) => rows,
            Layout::Count => panic!("{width}×{height} に行が入らない"),
        }
    }

    #[test]
    fn small_tiles_show_only_the_number() {
        let theme = Theme::default();
        for (width, height, expected) in [
            (146., 98., true),
            (146., 208., true),
            (304., 98., false),
            (304., 208., false),
        ] {
            let layout = Layout::fit(size(px(width), px(height)), 3, &theme);
            assert_eq!(layout == Layout::Count, expected, "{width}×{height}");
        }
    }

    #[test]
    fn dock_tile_shows_three_rows_and_the_rest_is_scrolled_to() {
        let dock = rows(780., 208., 3);
        assert_eq!((dock.visible, dock.last(), dock.shown(0.)), (3, 0, 0..3));
        assert!(dock.mark(0., &Theme::default()).is_none());

        let dock = rows(780., 208., 10);
        assert_eq!(dock.last(), 7);
        assert_eq!(dock.shown(0.), 0..3);
        assert_eq!(dock.shown(1.5), 1..5);
        assert_eq!(dock.shown(7.), 7..10);
        // 端より先へ引いている間。
        assert_eq!(dock.shown(-0.2), 0..3);
        assert_eq!(dock.shown(7.2), 7..10);
    }

    #[test]
    fn few_rows_use_the_free_space_and_start_at_the_top() {
        // ダッシュボードの 4×6 と、ドックの 4×2。
        for (tile, count, height, visible) in [
            ((621., 808.), 13, 53., 13),
            ((621., 808.), 11, 64., 11),
            ((621., 808.), 8, 68., 10),
            ((621., 808.), 1, 68., 10),
            ((621., 208.), 3, 57., 3),
            ((621., 208.), 1, 68., 2),
        ] {
            let rows = rows(tile.0, tile.1, count);
            let found = (rows.row.height.as_f32().round(), rows.visible, rows.last());
            assert_eq!(found, (height, visible, 0), "{tile:?} に {count} 行");
        }
        let inner = part::inner(size(px(621.), px(808.)), &Theme::default());
        assert_eq!(rows(621., 808., 8).area.top(), inner.top());
    }

    #[test]
    fn rows_stay_in_the_middle_of_a_low_tile() {
        for (height, count) in [
            (98., 1),
            (208., 1),
            (208., 2),
            (208., 3),
            (208., 9),
            (284., 1),
        ] {
            let area = rows(621., height, count).area;
            assert_eq!(area.center().y, px(height / 2.), "{height} に {count} 行");
        }
    }

    #[test]
    fn row_under_the_finger_follows_the_scroll() {
        let rows = rows(780., 208., 10);
        let middle = rows.area.origin + rows.row(1, 0.).center();
        assert_eq!(rows.at(middle, 0.), Some(1));
        assert_eq!(rows.at(middle, 4.), Some(5));
        let gap = rows.area.origin + point(px(20.), rows.row(1, 0.).top() - ROW_GAP / 2.);
        assert_eq!(rows.at(gap, 0.), None);
        assert_eq!(rows.at(point(px(20.), px(2.)), 0.5), None, "縁の余白");
    }

    #[test]
    fn mark_goes_from_the_top_to_the_bottom() {
        let (theme, rows) = (Theme::default(), rows(780., 208., 10));
        let mark = |scroll| rows.mark(scroll, &theme).unwrap().bounds;
        assert_eq!(mark(0.).top(), px(0.));
        assert!((mark(7.).bottom() - rows.area.size.height).abs() < px(0.1));
        assert!(mark(0.).left() >= rows.row(0, 0.).right());
    }

    #[test]
    fn words_stay_in_the_row_without_overlapping() {
        for theme in themes() {
            let now = SystemTime::now();
            for state in [AgentState::Waiting, AgentState::Working, AgentState::Done] {
                let mut agent = sample("長い".repeat(40).as_str(), state, Some(now));
                agent.said = "返答".repeat(80);
                for width in (190..1900).step_by(37) {
                    for height in [52., 57., 68.] {
                        let row = size(px(width as f32), px(height));
                        let options = Options { replies: true };
                        let parts = row_parts(&agent, row, now, options, &theme);
                        let whole = Bounds::new(Point::default(), row).dilate(px(0.1));
                        let texts: Vec<_> = parts
                            .iter()
                            .filter(|part| matches!(part.shape, Shape::Text { .. }))
                            .collect();
                        for (index, part) in texts.iter().enumerate() {
                            assert!(
                                whole.contains(&part.bounds.origin)
                                    && whole.contains(&part.bounds.bottom_right()),
                                "{width}×{height} {part:?}"
                            );
                            if let Shape::Text { text, size, .. } = &part.shape {
                                let needed = theme.face.width(text, *size);
                                assert!(needed <= part.bounds.size.width + px(0.1), "{text}");
                            }
                            let inside = part.bounds.inset(px(0.1));
                            let overlaps = |other: &&&Part| inside.intersects(&other.bounds);
                            assert!(texts[..index].iter().find(overlaps).is_none(), "{part:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn only_what_ended_long_ago_is_quiet() {
        use AgentState::{Done, Waiting, Working};
        let (theme, now) = (Theme::default(), SystemTime::now());
        let color = |state, minutes: u64| {
            let agent = sample(
                "a",
                state,
                now.checked_sub(Duration::from_secs(minutes * 60)),
            );
            let row = size(px(600.), px(60.));
            let parts = row_parts(&agent, row, now, Options { replies: true }, &theme);
            let words = ["返答待ち", "作業中", "完了"];
            let part = parts.iter().find_map(|part| match &part.shape {
                Shape::Text { text, color, .. } => words.contains(&&**text).then_some(*color),
                _ => None,
            });
            part.unwrap()
        };
        assert_ne!(color(Done, 59), theme.muted);
        assert_eq!(color(Done, 60), theme.muted);
        assert_ne!(color(Waiting, 600), theme.muted);
        assert_ne!(color(Working, 600), theme.muted);
    }

    #[test]
    fn length_of_the_state_is_told_in_one_unit() {
        let now = SystemTime::now();
        let text = |state, seconds| {
            let at = now.checked_sub(Duration::from_secs(seconds));
            since(&sample("a", state, at), now).unwrap()
        };
        use AgentState::{Done, Waiting, Working};
        assert_eq!(text(Working, 30), "たった今");
        assert_eq!(text(Waiting, 180), "3 分");
        assert_eq!(text(Working, 3600 * 5 + 1800), "5 時間");
        assert_eq!(text(Working, 3600 * 50), "2 日");
        assert_eq!(text(Done, 10), "たった今");
        assert_eq!(text(Done, 480), "8 分前");
        assert_eq!(since(&sample("a", Done, None), now), None);
    }
}
