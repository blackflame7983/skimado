//! 音量、マイク、明るさのタイルの、並べ方と、なぞる操作。描くのは `src/ui/` の、同じ名前のファイル。

use std::sync::Arc;

use gpui::{Bounds, Pixels, Point, Size, point, px, size};

use super::part::{self, LOW, MIN_BUTTON, MIN_TEXT};
use crate::{
    face::Face,
    platform::volume::{App, Line, Sound, Volume},
    theme::Theme,
};

/// 帯の高さの下限と上限。何本も並べるときは、次の帯までが指で狙える `MIN_BUTTON` になるように、下限を上げる。
const MIN_BAR: Pixels = px(56.);
const MAX_BAR: Pixels = px(72.);
/// 帯を横に何本も並べるときの、1本の幅の下限。
const WIDE_BAR: Pixels = px(420.);
/// 絵、名前、数字を並べられる、帯の幅の下限。これより狭ければ、全体の音量だけを大きく出す。
const NARROW_BAR: Pixels = px(170.);
/// 大きなタイルで、全体の音量とアプリの間を空ける長さ。
const LEAD: Pixels = px(20.);
/// これより狭い帯では、高くても、中身を `MIN_BAR` の帯と同じ大きさにする。大きくすると、名前を書く
/// 所がなくなる。
const SLIM_BAR: Pixels = px(260.);
/// 名前を書く幅の下限。
const MIN_NAME: Pixels = px(40.);
/// アプリがないことを、2行で書ける高さ。
const NOTICE: Pixels = px(44.);
/// 名前と数字の間と、数字と帯の端の間。
const SPACE: Pixels = px(8.);
const END: Pixels = px(18.);

/// 消音しているときに、数字の代わりに書く文。
pub const MUTED: &str = "消音";
/// 全体の音量の名前。
pub const MASTER: &str = "全体";
/// 音量の代わりに出す文。狭ければ、文節の間で折り返す。
pub const NO_OUTPUT: [&str; 2] = ["音の出力先が", "ありません"];
pub const NO_APPS: [&str; 2] = ["音を出しているアプリは", "ありません"];

pub const NO_MICROPHONE: [&str; 2] = ["マイクが", "ありません"];

/// マイクが入っているかを書く文。`room` に入らなければ、短くする。
pub fn microphone_label(is_muted: bool, font: Pixels, room: Pixels, face: Face) -> &'static str {
    let (long, short) = match is_muted {
        true => ("マイク オフ", "オフ"),
        false => ("マイク オン", "オン"),
    };
    if face.width(long, font) <= room {
        long
    } else {
        short
    }
}

/// 音量の1行。
#[derive(Clone)]
pub struct Entry {
    pub line: Line,
    pub name: Arc<str>,
    /// アプリのアイコンの場所。全体の音量なら `None`。
    pub icon: Option<Arc<str>>,
    pub volume: Volume,
}

/// 上から並べる行。先頭は、いつも全体の音量。
pub fn entries(sound: &Sound) -> Vec<Entry> {
    let Some(master) = sound.master else {
        return Vec::new();
    };
    let master = Entry {
        line: Line::Master,
        name: MASTER.into(),
        icon: None,
        volume: master,
    };
    let app = |app: &App| Entry {
        line: Line::App(app.id.clone()),
        name: app.name.clone(),
        icon: Some(app.icon.clone()),
        volume: app.volume,
    };
    [master]
        .into_iter()
        .chain(sound.apps.iter().map(app))
        .collect()
}

/// `entries` の数。
pub fn count(sound: &Sound) -> usize {
    sound.master.map_or(0, |_| 1 + sound.apps.len())
}

/// `next` を、前に並べた `last` の順に近づける。
///
/// 触ろうとした行が動かないように、鳴り続けているアプリの場所は変えない。残りの場所に、鳴り始めた
/// アプリ、鳴っていないアプリの順で詰める。どちらも、前の順のまま。
pub fn arrange(last: &[App], next: Vec<App>) -> Vec<App> {
    let place = |app: &App| last.iter().position(|last| last.id == app.id);
    let was_active = |app: &App| place(app).is_some_and(|at| last[at].is_active);
    let mut apps = next;
    apps.sort_by_key(|app| place(app).unwrap_or(usize::MAX));
    let (mut steady, mut others): (Vec<_>, Vec<_>) = apps
        .into_iter()
        .enumerate()
        .partition(|(_, app)| app.is_active && was_active(app));
    others.sort_by_key(|(_, app)| !app.is_active);

    let count = steady.len() + others.len();
    steady.reverse();
    others.reverse();
    (0..count)
        .filter_map(|at| {
            let stays = steady.last().is_some_and(|(place, _)| *place == at);
            let from = if stays { &mut steady } else { &mut others };
            from.pop().map(|(_, app)| app)
        })
        .collect()
}

/// 1本の帯。位置は、タイルの左上から数える。
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub bounds: Bounds<Pixels>,
    /// 押すと消音になるところ。絵は、この中央に描く。
    pub icon: Bounds<Pixels>,
    pub name: Option<Bounds<Pixels>>,
    pub value: Option<Bounds<Pixels>>,
    /// 絵と文字の大きさを決める高さ。
    pub scale: Pixels,
}

/// 中身の並べ方。
#[derive(Debug, PartialEq)]
pub enum Layout {
    /// タイル全体が、全体の音量の帯。絵と数字だけを、縦に並べる。
    Whole,
    /// 全体の音量の数字を大きく書き、その下に帯を1本置く。
    Large {
        number: Bounds<Pixels>,
        label: Bounds<Pixels>,
        bar: Bar,
    },
    /// 行ごとの帯。入らない分は、後ろから省く。
    Bars {
        bars: Vec<Bar>,
        /// アプリがないことを書くところ。
        notice: Option<Bounds<Pixels>>,
    },
}

impl Layout {
    /// 先頭が全体の音量の `count` 行を、大きさが `tile` のタイルに並べる。
    pub fn fit(tile: Size<Pixels>, count: usize, theme: &Theme) -> Self {
        Self::arrange(tile, count, true, theme)
    }

    /// どれも同じ重さの `count` 行を、大きさが `tile` のタイルに並べる。
    pub fn rows(tile: Size<Pixels>, count: usize, theme: &Theme) -> Self {
        Self::arrange(tile, count, false, theme)
    }

    /// `has_head` なら、先頭の行だけを離す。
    fn arrange(tile: Size<Pixels>, count: usize, has_head: bool, theme: &Theme) -> Self {
        let inner = part::inner(tile, theme);
        let Size { width, height } = inner.size;
        // 数字の広い書体では、名前の場所が足りなくなることがある。
        let bar = Bar::new(theme.face, Bounds::new(inner.origin, size(width, MIN_BAR)));
        if width >= NARROW_BAR && height >= MIN_BAR && bar.name.is_some() {
            Self::bars(inner, count, has_head, theme)
        } else if width >= px(90.) && height >= px(130.) {
            Self::large(inner, theme)
        } else {
            Self::Whole
        }
    }

    fn large(inner: Bounds<Pixels>, theme: &Theme) -> Self {
        let bar = (inner.size.height * 0.35).clamp(MIN_BAR, MAX_BAR);
        let label = px(28.);
        let number = inner.size.height - bar - label - theme.gap;
        let row = |top: Pixels, height: Pixels| {
            Bounds::new(
                inner.origin + point(Pixels::ZERO, top),
                size(inner.size.width, height),
            )
        };
        let bounds = row(number + label + theme.gap, bar);
        Self::Large {
            number: row(Pixels::ZERO, number),
            label: row(number, label),
            bar: Bar {
                icon: Bounds::new(bounds.origin, size(bar.min(bounds.size.width), bar)),
                bounds,
                name: None,
                value: None,
                scale: bar,
            },
        }
    }

    fn bars(inner: Bounds<Pixels>, count: usize, has_head: bool, theme: &Theme) -> Self {
        let Size { width, height } = inner.size;
        let fitting = |length: Pixels, each: Pixels, gap: Pixels| {
            (((length + gap) / (each + gap)).floor() as usize).max(1)
        };
        let columns = fitting(width, WIDE_BAR, theme.gap).min(3);
        let least = MIN_BAR.max(MIN_BUTTON - theme.gap);
        let rows = fitting(height, least, theme.gap);
        // 1列で足りれば、短い帯に分けない。
        let columns = columns.min(count.div_ceil(rows)).max(1);
        let count = count.min(rows * columns);
        let rows = count.div_ceil(columns).max(1);

        let gaps = theme.gap * (rows - 1) as f32;
        // 空いていれば、全体の音量だけを離す。
        let lead = match has_head && columns == 1 && rows > 1 {
            true => (height - gaps - least * rows as f32).clamp(Pixels::ZERO, LEAD),
            false => Pixels::ZERO,
        };
        let bar = size(
            (width - theme.gap * (columns - 1) as f32) / columns as f32,
            ((height - gaps - lead) / rows as f32).min(MAX_BAR),
        );
        let used = bar.height * rows as f32 + gaps + lead;
        let has_notice = has_head && count == 1 && height - used - theme.gap >= NOTICE;
        // 低いタイルでは、上下の中央にそろえる。
        let top = match height > LOW || has_notice {
            true => Pixels::ZERO,
            false => (height - used) / 2.,
        };
        let bars: Vec<_> = (0..count)
            .map(|index| {
                let (column, row) = (index / rows, index % rows);
                let down = (bar.height + theme.gap) * row as f32;
                let below = if row > 0 { lead } else { Pixels::ZERO };
                let shift = point((bar.width + theme.gap) * column as f32, top + down + below);
                Bar::new(theme.face, Bounds::new(inner.origin + shift, bar))
            })
            .collect();
        let notice = has_notice.then(|| {
            let below = used + theme.gap;
            let rest = size(width, height - below);
            Bounds::new(inner.origin + point(Pixels::ZERO, below), rest)
        });
        Self::Bars { bars, notice }
    }

    /// 全体の音量から順に並べた帯と、その中の消音のボタン。
    fn touchable(&self, tile: Size<Pixels>) -> Vec<(Bounds<Pixels>, Bounds<Pixels>)> {
        let whole = Bounds::new(Point::default(), tile);
        match self {
            Self::Whole => vec![(whole, whole)],
            Self::Large { bar, .. } => vec![(bar.bounds, bar.icon)],
            Self::Bars { bars, .. } => bars.iter().map(|bar| (bar.bounds, bar.icon)).collect(),
        }
    }

    /// `position` にある帯の番号と、幅。
    pub fn bar_at(&self, position: Point<Pixels>, tile: Size<Pixels>) -> Option<(usize, Pixels)> {
        let bars = self.touchable(tile);
        let index = bars.iter().position(|(bar, _)| bar.contains(&position))?;
        Some((index, bars[index].0.size.width))
    }

    /// `position` にある、消音のボタンの番号。
    pub fn icon_at(&self, position: Point<Pixels>, tile: Size<Pixels>) -> Option<usize> {
        let bars = self.touchable(tile);
        bars.iter().position(|(_, icon)| icon.contains(&position))
    }
}

impl Bar {
    fn new(face: Face, bounds: Bounds<Pixels>) -> Self {
        let Size { width, height } = bounds.size;
        let scale = match width < SLIM_BAR {
            true => MIN_BAR,
            false => height,
        };
        let icon = Bounds::new(bounds.origin, size(scale.max(px(60.)), height));
        let column = |left: Pixels, width: Pixels| {
            Bounds::new(point(left, bounds.top()), size(width, height))
        };
        let value = value_width(face, scale);
        let end = bounds.right() - END;
        let name = end - value - SPACE - icon.right();
        Self {
            bounds,
            icon,
            name: (name >= MIN_NAME).then(|| column(icon.right(), name)),
            value: Some(column(end - value, value)),
            scale,
        }
    }
}

/// `Bar::scale` に合わせた、名前の文字の大きさ。
pub fn name_size(scale: Pixels) -> Pixels {
    (scale * 0.34).clamp(MIN_TEXT, px(22.))
}

/// `Bar::scale` に合わせた、数字の大きさ。
pub fn number_size(scale: Pixels) -> Pixels {
    (scale * 0.4).clamp(MIN_TEXT, px(28.))
}

/// 「100」と「消音」の、どちらも入る幅。
fn value_width(face: Face, scale: Pixels) -> Pixels {
    let number = face.width("100", number_size(scale));
    number.max(face.width(MUTED, name_size(scale)))
}

/// 0 から 100 の、画面に出す数字。
pub fn percent(level: f32) -> u32 {
    (level * 100.).round() as u32
}

/// なぞっている帯。`what` は、変える相手。
#[derive(Clone)]
pub struct Slide<T> {
    pub what: T,
    /// なぞり始めたときの値。
    from: f32,
    /// 今の値。0 から 1。
    pub level: f32,
}

impl<T> Slide<T> {
    pub fn new(what: T, from: f32) -> Self {
        Self {
            what,
            from,
            level: from,
        }
    }

    /// なぞり始めてから、帯の幅の `share` だけ右へ動いた。変わったら `true`。
    ///
    /// 触れた位置には合わせない。合わせると、触れただけで大きな音になる。
    pub fn follow(&mut self, share: f32) -> bool {
        // 画面に出す数字と同じ刻みにする。
        let level = ((self.from + share) * 100.).round().clamp(0., 100.) / 100.;
        let is_changed = self.level != level;
        self.level = level;
        is_changed
    }
}

/// `line` の音量。
pub fn volume(sound: &Sound, line: &Line) -> Option<Volume> {
    match line {
        Line::Master => sound.master,
        Line::Microphone => sound.microphone,
        Line::App(id) => {
            let app = sound.apps.iter().find(|app| app.id == *id)?;
            Some(app.volume)
        }
    }
}

/// `line` の音量を変える。
pub fn set_volume(sound: &mut Sound, line: &Line, new: Volume) {
    match line {
        Line::Master => sound.master = sound.master.map(|_| new),
        Line::Microphone => sound.microphone = sound.microphone.map(|_| new),
        Line::App(id) => {
            for app in sound.apps.iter_mut().filter(|app| app.id == *id) {
                app.volume = new;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::part::tests::{themes, tiles};

    fn app(id: &str, is_active: bool) -> App {
        App {
            id: id.into(),
            name: id.into(),
            icon: id.into(),
            volume: Volume {
                level: 1.,
                is_muted: false,
            },
            is_active,
        }
    }

    /// 音を出しているアプリの後ろに `*` を付けて並べたもの。
    fn apps(list: &str) -> Vec<App> {
        list.split_whitespace()
            .map(|name| app(name.trim_end_matches('*'), name.ends_with('*')))
            .collect()
    }

    fn arranged(last: &str, next: &str) -> String {
        let names = arrange(&apps(last), apps(next));
        let name = |app: &App| format!("{}{}", app.id, if app.is_active { "*" } else { "" });
        names.iter().map(name).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn apps_making_sound_come_first_and_the_others_keep_their_place() {
        // 初めて並べるとき。
        assert_eq!(arranged("", "a b* c d*"), "b* d* a c");
        // 変わらないとき。
        assert_eq!(arranged("b* d* a c", "a b* c d*"), "b* d* a c");
        // 止まっても、その場に残る。
        assert_eq!(arranged("b* d* a c", "a b c d*"), "b d* a c");
        // 鳴り始めたものは、鳴っていないものの前へ出る。鳴っているものは動かない。
        assert_eq!(arranged("b* d* a c", "a b* c* d*"), "b* d* c* a");
        assert_eq!(arranged("b d* a c", "a b c* d*"), "c* d* b a");
        // 終わったアプリと、新しいアプリ。
        assert_eq!(arranged("b* d* a c", "a c d* e f*"), "d* f* a c e");
    }

    #[test]
    fn dock_tiles_look_like_the_agreed_sample() {
        let theme = Theme::default();
        let fit = |width, height, count| Layout::fit(size(px(width), px(height)), count, &theme);
        let rows = |layout: Layout| match layout {
            Layout::Bars { bars, notice } => (bars.len(), notice.is_some()),
            other => panic!("{other:?}"),
        };
        // 4×2 と 2×2。
        assert_eq!(rows(fit(621., 208., 6)), (3, false));
        assert_eq!(rows(fit(305., 208., 6)), (3, false));
        assert_eq!(rows(fit(621., 208., 1)), (1, true));
        // 6×2 では、2列になる。
        assert_eq!(rows(fit(938., 208., 9)), (6, false));
        assert_eq!(rows(fit(938., 208., 3)), (3, false));
        // ダッシュボードの 4×3。
        assert_eq!(rows(fit(621., 458., 9)), (6, false));
        // 1×2 と 1×1。
        assert!(matches!(fit(146., 208., 6), Layout::Large { .. }));
        assert_eq!(fit(146., 98., 6), Layout::Whole);
    }

    #[test]
    fn rows_of_equal_weight_are_not_led_by_the_first() {
        let theme = Theme::default();
        let steps = |layout: Layout| {
            let Layout::Bars { bars, notice } = layout else {
                panic!("{layout:?}");
            };
            assert!(notice.is_none());
            let tops = bars
                .windows(2)
                .map(|pair| pair[1].bounds.top() - pair[0].bounds.top());
            tops.collect::<Vec<_>>()
        };
        let tile = size(px(621.), px(458.));
        let rows = steps(Layout::rows(tile, 3, &theme));
        assert_eq!(rows[0], rows[1]);
        let led = steps(Layout::fit(tile, 3, &theme));
        assert!(led[0] > led[1]);
        assert!(steps(Layout::rows(size(px(621.), px(208.)), 1, &theme)).is_empty());
    }

    #[test]
    fn everything_stays_inside_the_tile_without_overlapping() {
        for theme in themes() {
            let within = |outer: &Bounds<Pixels>, inner: &Bounds<Pixels>| {
                let outer = outer.dilate(px(0.01));
                outer.contains(&inner.origin) && outer.contains(&inner.bottom_right())
            };
            for tile in tiles() {
                let whole = Bounds::new(Point::default(), tile);
                for count in [1, 2, 3, 7, 20] {
                    let (bars, others) = match Layout::fit(tile, count, &theme) {
                        Layout::Whole => continue,
                        Layout::Large { number, label, bar } => (vec![bar], vec![number, label]),
                        Layout::Bars { bars, notice } => {
                            let is_named = bars.iter().all(|bar| bar.name.is_some());
                            assert!(is_named, "{tile:?} {count}");
                            (bars, notice.into_iter().collect())
                        }
                    };
                    assert!(!bars.is_empty() && bars.len() <= count);
                    for pair in bars.windows(2) {
                        let step = pair[1].bounds.top() - pair[0].bounds.top();
                        let is_below = step > px(0.);
                        assert!(
                            !is_below || step >= MIN_BUTTON - px(0.01),
                            "{tile:?} {step}"
                        );
                    }
                    let mut all = others;
                    for bar in &bars {
                        assert!(
                            bar.bounds.size.height >= MIN_BAR - px(0.01),
                            "{tile:?} {bar:?}"
                        );
                        let pieces: Vec<_> = [Some(bar.icon), bar.name, bar.value]
                            .into_iter()
                            .flatten()
                            .collect();
                        for (index, piece) in pieces.iter().enumerate() {
                            assert!(within(&bar.bounds, piece), "{tile:?} {bar:?}");
                            for other in &pieces[..index] {
                                let apart =
                                    !piece.inset(px(0.01)).intersects(&other.inset(px(0.01)));
                                assert!(apart, "{tile:?} {bar:?}");
                            }
                        }
                        all.push(bar.bounds);
                    }
                    for (index, one) in all.iter().enumerate() {
                        assert!(within(&whole, one), "{tile:?} {count} {one:?}");
                        for other in &all[..index] {
                            let apart = !one.inset(px(0.01)).intersects(&other.inset(px(0.01)));
                            assert!(apart, "{tile:?} {count} {one:?} {other:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn finger_finds_the_bar_and_the_mute_button() {
        let (theme, tile) = (Theme::default(), size(px(621.), px(208.)));
        let layout = Layout::fit(tile, 3, &theme);
        let at = |x, y| {
            let position = point(px(x), px(y));
            let bar = layout.bar_at(position, tile).map(|(bar, _)| bar);
            (bar, layout.icon_at(position, tile))
        };
        assert_eq!(at(30., 40.), (Some(0), Some(0)));
        assert_eq!(at(300., 40.), (Some(0), None));
        assert_eq!(at(30., 180.), (Some(2), Some(2)));
        assert_eq!(at(300., 72.), (None, None), "帯の間");
        assert_eq!(at(5., 40.), (None, None), "余白");
        let small = size(px(146.), px(98.));
        let whole = Layout::fit(small, 3, &theme);
        let corner = point(px(140.), px(90.));
        assert_eq!(whole.bar_at(corner, small), Some((0, px(146.))));
        assert_eq!(whole.icon_at(corner, small), Some(0));
    }

    #[test]
    fn slide_moves_from_the_level_it_started_at() {
        let mut slide = Slide::new(Line::Master, 0.3);
        assert!(!slide.follow(0.));
        assert!(slide.follow(0.25));
        assert_eq!(slide.level, 0.55);
        assert!(!slide.follow(0.2501), "同じ数字");
        assert!(slide.follow(9.));
        assert_eq!(slide.level, 1.);
        assert!(slide.follow(-9.));
        assert_eq!(slide.level, 0.);
        // 端より先へ行っても、戻すと、指の位置に合った音量になる。
        assert!(slide.follow(0.1));
        assert_eq!(slide.level, 0.4);
    }

    #[test]
    fn only_the_chosen_line_changes() {
        let mut sound = Sound {
            master: None,
            microphone: Some(Volume {
                level: 0.8,
                is_muted: false,
            }),
            apps: apps("a b"),
        };
        let quiet = Volume {
            level: 0.1,
            is_muted: true,
        };
        set_volume(&mut sound, &Line::App("b".into()), quiet);
        set_volume(&mut sound, &Line::Master, quiet);
        assert_eq!(volume(&sound, &Line::App("b".into())), Some(quiet));
        assert_eq!(volume(&sound, &Line::App("a".into())).unwrap().level, 1.);
        assert_eq!(sound.master, None, "出力先がなければ、変えない");
        assert!(entries(&sound).is_empty());
        assert_eq!(volume(&sound, &Line::Microphone).unwrap().level, 0.8);
        set_volume(&mut sound, &Line::Microphone, quiet);
        assert_eq!(volume(&sound, &Line::Microphone), Some(quiet));
    }

    /// 切れた文では、オンかオフかがわからない。
    #[test]
    fn microphone_always_says_whether_it_is_on() {
        for theme in themes() {
            for (room, font) in [(52., 12.), (134., 18.), (290., 24.)] {
                let label = |is_muted| {
                    let (font, room) = (px(font), px(room));
                    let label = microphone_label(is_muted, font, room, theme.face);
                    assert!(theme.face.width(label, font) <= room, "{label} {room}");
                    label
                };
                assert!(label(false).ends_with("オン") && label(true).ends_with("オフ"));
            }
        }
    }
}
