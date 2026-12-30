//! タイマーの状態と、タイルの並べ方。描くのは `src/ui/timer.rs`。

use std::time::{Duration, Instant};

use gpui::{Bounds, Pixels, Point, Size, point, px, size};

use super::part::{self, GROUP_GAP, MIN_BUTTON, MIN_TEXT};
use crate::{face::Face, text, theme::Theme};

const MINUTE: Duration = Duration::from_secs(60);
/// 足していける長さの上限。`23:59:59` より長い残りは、書く所がない。
const LONGEST: Duration = Duration::from_secs(24 * 60 * 60);
/// 書いた秒が変わる時刻より、これだけ遅れて描き直す。早く起きると、1秒のあいだ古い数字が残る。
const MARGIN: Duration = Duration::from_millis(3);

/// 1本のタイマー。どのタイルにも、同じものを映す。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Timer {
    #[default]
    Idle,
    Running {
        total: Duration,
        end: Instant,
    },
    Paused {
        total: Duration,
        left: Duration,
    },
    /// 時間になって、止められるのを待っている。
    Done {
        total: Duration,
    },
}

/// タイルのボタンでできること。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// この分数で始める。
    Start(u32),
    Pause,
    Resume,
    /// 1分足す。
    More,
    /// やめる。時間になっていれば、音も止める。
    Stop,
}

impl Timer {
    pub fn apply(&mut self, command: Command, now: Instant) {
        *self = match (*self, command) {
            (_, Command::Start(minutes)) => {
                let total = MINUTE * minutes;
                let end = now + total;
                Self::Running { total, end }
            }
            (Self::Running { total, .. }, Command::Pause) => Self::Paused {
                total,
                left: self.left(now),
            },
            (Self::Paused { total, left }, Command::Resume) => Self::Running {
                total,
                end: now + left,
            },
            (Self::Running { total, end }, Command::More) if total + MINUTE <= LONGEST => {
                Self::Running {
                    total: total + MINUTE,
                    end: end + MINUTE,
                }
            }
            (Self::Paused { total, left }, Command::More) if total + MINUTE <= LONGEST => {
                Self::Paused {
                    total: total + MINUTE,
                    left: left + MINUTE,
                }
            }
            (_, Command::Stop) => Self::Idle,
            // 押してから届くまでに、状態が変わっていた。
            (same, Command::Pause | Command::Resume | Command::More) => same,
        };
    }

    /// 時間になっていれば `Done` にして、`true` を返す。
    pub fn finish(&mut self, now: Instant) -> bool {
        match *self {
            Self::Running { total, end } if now >= end => {
                *self = Self::Done { total };
                true
            }
            _ => false,
        }
    }

    pub fn left(&self, now: Instant) -> Duration {
        match *self {
            Self::Running { end, .. } => end.saturating_duration_since(now),
            Self::Paused { left, .. } => left,
            Self::Idle | Self::Done { .. } => Duration::ZERO,
        }
    }

    /// 残りの割合。1 から 0 まで。
    pub fn share(&self, now: Instant) -> f32 {
        match *self {
            Self::Running { total, .. } | Self::Paused { total, .. } => {
                self.left(now).div_duration_f32(total).min(1.)
            }
            Self::Idle | Self::Done { .. } => 0.,
        }
    }

    /// 動いていれば、次に書き換えるまでの時間。`is_shown` でなければ、時間になるまで。
    pub fn next(&self, now: Instant, is_shown: bool) -> Option<Duration> {
        let Self::Running { .. } = self else {
            return None;
        };
        let left = self.left(now);
        Some(match is_shown {
            true => left - Duration::from_secs(seconds(left).saturating_sub(1)).min(left) + MARGIN,
            false => left + MARGIN,
        })
    }

    /// 時間になったタイマーの長さを書いたもの。
    pub fn done(&self) -> Option<String> {
        match self {
            Self::Done { total } => Some(length(*total)),
            _ => None,
        }
    }
}

/// `4:32` か `1:04:32` の形の残り。始めた直後に `5:00` と出るように、端数は切り上げる。
pub fn clock(left: Duration) -> String {
    let seconds = seconds(left);
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

pub fn seconds(left: Duration) -> u64 {
    left.as_secs() + u64::from(left.subsec_nanos() > 0)
}

/// `5 分` か `1 時間 30 分` の形の長さ。
pub fn length(total: Duration) -> String {
    let minutes = total.as_secs() / 60;
    match (minutes / 60, minutes % 60) {
        (0, minutes) => text::date::minutes(minutes),
        (hours, 0) => text::date::hours(hours),
        (hours, minutes) => text::date::hours_minutes(hours, minutes),
    }
}

/// 0 時から `now` たった時刻から、`left` たったときの、`14:52` の形の時刻。
///
/// 端数は、足してから1回だけ丸める。別々に丸めると、描くたびに1分ずれることがある。
pub fn end_of(left: Duration, now: Duration) -> String {
    let end = (now + left + Duration::from_millis(500)).as_secs() / 60;
    format!("{}:{:02}", end / 60 % 24, end % 60)
}

/// 時間のボタンが、これより大きくなるなら、ボタンを増やす代わりに広げない。
const MAX_BUTTON: Pixels = px(140.);
const BAR: Pixels = px(8.);

/// 1行の文字。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    pub bounds: Bounds<Pixels>,
    pub size: Pixels,
}

/// 中身の並べ方。位置は、タイルの左上から数える。
#[derive(Debug, Default, PartialEq)]
pub struct Layout {
    /// 残りの時間か、「時間です」。
    pub main: Option<Line>,
    /// 残りの割合の棒。
    pub bar: Option<Bounds<Pixels>>,
    /// 終わる時刻か、短い説明。
    pub note: Option<Line>,
    pub buttons: Vec<(Command, Bounds<Pixels>)>,
    /// タイル全体を押したとき。
    pub whole: Option<Command>,
}

impl Layout {
    /// `minutes` は、始める前に並べる分数。空ではない。
    pub fn fit(tile: Size<Pixels>, timer: &Timer, minutes: &[u32], theme: &Theme) -> Self {
        let inner = part::inner_for_buttons(tile, theme);
        match timer {
            Timer::Idle => Self::idle(tile, inner, minutes, theme),
            Timer::Done { .. } => Self::done(inner),
            Timer::Running { .. } => Self::active(inner, false, theme),
            Timer::Paused { .. } => Self::active(inner, true, theme),
        }
    }

    /// 分数のボタンを、入るだけ並べる。小さなタイルでは、先頭の分数だけを、タイル全体で押す。
    fn idle(tile: Size<Pixels>, inner: Bounds<Pixels>, minutes: &[u32], theme: &Theme) -> Self {
        let whole = Self {
            whole: minutes.first().copied().map(Command::Start),
            ..Self::default()
        };
        if tile.width < px(200.) && tile.height < px(300.) {
            return whole;
        }
        let side =
            |length: Pixels, count: usize| (length - theme.gap * (count - 1) as f32) / count as f32;
        let cell = |count: usize, columns: usize| {
            let rows = count.div_ceil(columns);
            size(
                side(inner.size.width, columns),
                side(inner.size.height, rows),
            )
        };
        let grid = (1..=minutes.len()).rev().find_map(|count| {
            let shortest = |columns: &usize| {
                let cell = cell(count, *columns);
                cell.width.min(cell.height)
            };
            // 最後の行が半端にならない並べ方があれば、少し小さくても、そちらにする。
            let largest =
                (1..=count).fold(px(0.), |largest, columns| largest.max(shortest(&columns)));
            let enough = (largest * 0.75).max(MIN_BUTTON);
            let rank = |columns: &usize| {
                let is_even = count % columns == 0 && shortest(columns) >= enough;
                (is_even, shortest(columns).as_f32())
            };
            let columns = (1..=count).max_by(|a, b| {
                let (a, b) = (rank(a), rank(b));
                a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
            })?;
            (shortest(&columns) >= MIN_BUTTON).then_some((count, columns))
        });
        let Some((count, columns)) = grid else {
            return whole;
        };
        let cell = cell(count, columns);
        let place = |index: usize| {
            let step = cell + size(theme.gap, theme.gap);
            let shift = point(
                step.width * (index % columns) as f32,
                step.height * (index / columns) as f32,
            );
            Bounds::new(inner.origin + shift, cell)
        };
        let starts = minutes[..count].iter().copied().map(Command::Start);
        Self {
            buttons: starts
                .enumerate()
                .map(|(index, start)| (start, place(index)))
                .collect(),
            ..Self::default()
        }
    }

    fn done(inner: Bounds<Pixels>) -> Self {
        let Size { width, height } = inner.size;
        // 「時間です」が、余裕を残して入る大きさ。いちばん小さいタイルでは、縁の余白にも書く。
        let main = (width * 0.22).min(height * 0.42).clamp(MIN_TEXT, px(96.));
        let width = width.max(main * 4.);
        let left = inner.center().x - width / 2.;
        let note = (main * 0.42).clamp(px(14.), px(30.));
        let has_note = height >= main * 1.3 + note * 1.6;
        let used = main * 1.3 + if has_note { note * 1.6 } else { px(0.) };
        let top = inner.top() + (height - used) / 2.;
        let line = |top: Pixels, height: Pixels, font: Pixels| Line {
            bounds: Bounds::new(point(left, top), size(width, height)),
            size: font,
        };
        Self {
            main: Some(line(top, main * 1.3, main)),
            note: has_note.then(|| line(top + main * 1.3, note * 1.6, note)),
            whole: Some(Command::Stop),
            ..Self::default()
        }
    }

    fn active(inner: Bounds<Pixels>, is_paused: bool, theme: &Theme) -> Self {
        let Size { width, height } = inner.size;
        let toggle = match is_paused {
            true => Command::Resume,
            false => Command::Pause,
        };
        let two = &[toggle, Command::Stop][..];
        let three = &[toggle, Command::More, Command::Stop][..];
        let gap = theme.gap;
        let row = |count: usize, side: Pixels| side * count as f32 + gap * (count - 1) as f32;

        let is_tall = height >= px(300.) && width >= px(240.);
        if !is_tall && (width >= px(480.) || height < px(150.) && width >= px(250.)) {
            // 左に時間、右にボタン。
            let commands = if width >= px(480.) { three } else { two };
            let side = (width * 0.166).clamp(MIN_BUTTON, MAX_BUTTON);
            let used = row(commands.len(), side);
            let start = inner.right() - used;
            let time = size(width - used - GROUP_GAP, height);
            Self {
                buttons: place_row(commands, point(start, inner.top()), size(side, height), gap),
                ..Self::time(
                    theme.face,
                    Bounds::new(inner.origin, time),
                    false,
                    height >= px(120.),
                )
            }
        } else if width >= row(2, MIN_BUTTON) && height >= px(150.) {
            // 上に時間、下にボタン。
            let has_three = is_tall && width >= row(3, MIN_BUTTON);
            let commands = if has_three { three } else { two };
            let count = commands.len() as f32;
            let button = size(
                (width - gap * (count - 1.)) / count,
                (height * 0.41).clamp(MIN_BUTTON, px(124.)),
            );
            let time = size(width, height - button.height - gap);
            let start = inner.origin + point(px(0.), time.height + gap);
            Self {
                buttons: place_row(commands, start, button, gap),
                ..Self::time(theme.face, Bounds::new(inner.origin, time), is_tall, true)
            }
        } else if height >= row(2, MIN_BUTTON) && width >= MIN_BUTTON {
            // 細いタイル。動いている間は全体で止め、止まっていれば、縦に2つ並べる。
            if !is_paused {
                return Self {
                    whole: Some(Command::Pause),
                    ..Self::time(theme.face, inner, true, true)
                };
            }
            let button = size(width, (height - gap) / 2.);
            let below = point(px(0.), button.height + gap);
            Self {
                buttons: vec![
                    (Command::Resume, Bounds::new(inner.origin, button)),
                    (Command::Stop, Bounds::new(inner.origin + below, button)),
                ],
                ..Self::default()
            }
        } else {
            // 止めておくボタンと、やめるボタンの両方は置けない。
            Self {
                whole: Some(Command::Stop),
                ..Self::time(theme.face, inner, false, false)
            }
        }
    }

    /// `area` の中央に、残りの時間と、その下の棒と説明を置く。
    fn time(face: Face, area: Bounds<Pixels>, has_note: bool, has_bar: bool) -> Self {
        let Size { width, height } = area.size;
        let note = (height * 0.1).clamp(px(14.), px(24.));
        let below = if has_bar { BAR + height * 0.08 } else { px(0.) }
            + if has_note { note * 1.8 } else { px(0.) };
        // `10:00` が入る大きさ。`1:00:00` は、描くときに縮める。
        let size_of = (width / face.width("00:00", px(1.)).as_f32())
            .min((height - below) / 1.1)
            .min(px(170.));
        let used = size_of * 1.1 + below;
        let top = area.top() + (height - used) / 2.;
        let line =
            |top: Pixels, height: Pixels| Bounds::new(point(area.left(), top), size(width, height));
        let bar = top + size_of * 1.1 + height * 0.04;
        Self {
            main: Some(Line {
                bounds: line(top, size_of * 1.1),
                size: size_of,
            }),
            bar: has_bar.then(|| line(bar, BAR).inset_sides(width * 0.04)),
            note: has_note.then(|| Line {
                bounds: line(top + used - note * 1.8, note * 1.8),
                size: note,
            }),
            ..Self::default()
        }
    }

    /// `position` を押したときにすること。
    pub fn at(&self, position: Point<Pixels>) -> Option<Command> {
        let button = self
            .buttons
            .iter()
            .find(|(_, bounds)| bounds.contains(&position));
        button.map(|(command, _)| *command).or(self.whole)
    }
}

fn place_row(
    commands: &[Command],
    start: Point<Pixels>,
    button: Size<Pixels>,
    gap: Pixels,
) -> Vec<(Command, Bounds<Pixels>)> {
    commands
        .iter()
        .enumerate()
        .map(|(index, &command)| {
            let shift = point((button.width + gap) * index as f32, px(0.));
            (command, Bounds::new(start + shift, button))
        })
        .collect()
}

trait InsetSides {
    fn inset_sides(self, by: Pixels) -> Self;
}

impl InsetSides for Bounds<Pixels> {
    /// 左右だけを縮める。
    fn inset_sides(self, by: Pixels) -> Self {
        Bounds::new(
            self.origin + point(by, px(0.)),
            size(self.size.width - by * 2., self.size.height),
        )
    }
}

#[cfg(test)]
mod tests {
    use Command::{More, Pause, Resume, Start, Stop};

    use super::*;
    use crate::widgets::part::{
        Part,
        tests::{check, themes, tiles},
    };

    const MINUTES: [u32; 4] = [3, 5, 10, 25];

    fn secs(seconds: f32) -> Duration {
        Duration::from_secs_f32(seconds)
    }

    #[test]
    fn timer_counts_down_pauses_and_finishes() {
        let start = Instant::now();
        let at = |seconds| start + secs(seconds);
        let mut timer = Timer::default();
        timer.apply(Start(5), start);
        assert_eq!(clock(timer.left(start)), "5:00");
        assert_eq!(clock(timer.left(at(0.5))), "5:00");
        assert_eq!(clock(timer.left(at(1.))), "4:59");
        timer.apply(Pause, at(60.));
        assert_eq!(
            clock(timer.left(at(500.))),
            "4:00",
            "止めている間は減らない"
        );
        timer.apply(More, at(500.));
        timer.apply(Resume, at(500.));
        assert_eq!(clock(timer.left(at(501.))), "4:59");
        assert!(
            (timer.share(at(530.)) - 0.75).abs() < 1e-3,
            "6 分のうち 4.5 分"
        );
        assert!(!timer.finish(at(799.9)));
        assert!(timer.finish(at(800.)));
        assert!(!timer.finish(at(900.)), "1回だけ");
        assert_eq!(timer.done().as_deref(), Some("6 分"));
        timer.apply(Stop, at(900.));
        assert_eq!(timer, Timer::Idle);
    }

    #[test]
    fn command_that_comes_too_late_changes_nothing() {
        let now = Instant::now();
        for command in [Pause, Resume, More] {
            let mut timer = Timer::Done { total: MINUTE };
            timer.apply(command, now);
            assert_eq!(timer, Timer::Done { total: MINUTE }, "{command:?}");
        }
        let mut longest = Timer::default();
        longest.apply(Start(24 * 60), now);
        let same = longest;
        longest.apply(More, now);
        assert_eq!(longest, same);
    }

    #[test]
    fn number_is_redrawn_just_after_it_changes() {
        let start = Instant::now();
        let mut timer = Timer::default();
        assert_eq!(timer.next(start, true), None);
        timer.apply(Start(1), start);
        let mut now = start;
        let mut shown = Vec::new();
        while !timer.finish(now) {
            shown.push(clock(timer.left(now)));
            now += timer.next(now, true).unwrap();
        }
        assert_eq!(shown.len(), 60, "{shown:?}");
        assert_eq!((&*shown[0], &*shown[59]), ("1:00", "0:01"));
        // 隠れていれば、時間になるまで起きない。
        assert_eq!(timer, Timer::Done { total: MINUTE });
        timer.apply(Start(1), start);
        assert_eq!(timer.next(start, false), Some(MINUTE + MARGIN));
    }

    #[test]
    fn long_times_are_written_with_hours() {
        for (seconds, expected) in [(59., "0:59"), (3599.5, "1:00:00"), (5400., "1:30:00")] {
            assert_eq!(clock(secs(seconds)), expected);
        }
        for (minutes, expected) in [(5, "5 分"), (60, "1 時間"), (90, "1 時間 30 分")] {
            assert_eq!(length(MINUTE * minutes), expected);
        }
        let at = |hour: u64, minute: u64, seconds: f32| {
            Duration::from_secs(hour * 3600 + minute * 60) + secs(seconds)
        };
        assert_eq!(end_of(secs(300.), at(14, 47, 0.)), "14:52");
        assert_eq!(end_of(secs(300.), at(23, 58, 30.)), "0:03");
        // 14:51:59.95 に終わるタイマーは、いつ描いても同じ。
        for passed in 0..50 {
            let passed = passed as f32 * 0.1;
            let end = end_of(secs(300. - passed), at(14, 46, 59.95 + passed));
            assert_eq!(end, "14:52", "{passed}");
        }
    }

    fn state(name: &str) -> Timer {
        let now = Instant::now();
        let mut timer = Timer::default();
        if name != "idle" {
            timer.apply(Start(5), now);
        }
        match name {
            "paused" => timer.apply(Pause, now),
            "done" => timer = Timer::Done { total: MINUTE * 5 },
            _ => {}
        }
        timer
    }

    fn commands(name: &str, width: f32, height: f32) -> (Vec<Command>, Option<Command>) {
        let tile = size(px(width), px(height));
        let layout = Layout::fit(tile, &state(name), &MINUTES, &Theme::default());
        let buttons = layout.buttons.iter().map(|(command, _)| *command);
        (buttons.collect(), layout.whole)
    }

    #[test]
    fn dock_tiles_look_like_the_agreed_sample() {
        let starts: Vec<_> = MINUTES.map(Start).into();
        // 4×2
        assert_eq!(commands("idle", 621., 208.), (starts.clone(), None));
        assert_eq!(
            commands("running", 621., 208.),
            (vec![Pause, More, Stop], None)
        );
        // 2×2
        assert_eq!(commands("idle", 305., 208.), (starts.clone(), None));
        assert_eq!(commands("paused", 305., 208.), (vec![Resume, Stop], None));
        // 1×2
        assert_eq!(commands("idle", 146., 208.), (vec![], Some(Start(3))));
        assert_eq!(commands("running", 146., 208.), (vec![], Some(Pause)));
        assert_eq!(commands("paused", 146., 208.), (vec![Resume, Stop], None));
        // 1×1
        assert_eq!(commands("running", 146., 98.), (vec![], Some(Stop)));
        // ダッシュボードの 4×3
        assert_eq!(commands("idle", 621., 458.), (starts, None));
        assert_eq!(
            commands("running", 621., 458.),
            (vec![Pause, More, Stop], None)
        );
        for (width, height) in [(621., 208.), (305., 208.), (146., 98.), (621., 458.)] {
            assert_eq!(commands("done", width, height), (vec![], Some(Stop)));
        }
    }

    #[test]
    fn last_row_of_the_minutes_is_full_when_it_can_be() {
        // 3列2行のタイルを、厚くしていったとき。
        for height in [208., 268., 308., 368., 458.] {
            let tile = size(px(463.), px(height));
            let layout = Layout::fit(tile, &Timer::Idle, &MINUTES, &Theme::default());
            let tops: Vec<_> = layout.buttons.iter().map(|(_, at)| at.top()).collect();
            let mut rows: Vec<_> = tops.chunk_by(|a, b| a == b).map(<[_]>::len).collect();
            rows.dedup();
            assert_eq!(rows.len(), 1, "{height}: {rows:?}");
        }
    }

    /// 5つは1列か1行にしかそろわないので、細長くするより、半端なほうがよい。
    #[test]
    fn buttons_are_not_made_thin_just_to_fill_the_last_row() {
        let tile = size(px(463.), px(308.));
        let minutes = [3, 5, 10, 25, 60];
        let layout = Layout::fit(tile, &Timer::Idle, &minutes, &Theme::default());
        assert_eq!(layout.buttons.len(), 5);
        assert!(layout.buttons[0].1.size.width > px(100.));
    }

    #[test]
    fn everything_fits_and_every_button_can_be_pressed() {
        for theme in themes() {
            for tile in tiles() {
                for name in ["idle", "running", "paused", "done"] {
                    let layout = Layout::fit(tile, &state(name), &MINUTES, &theme);
                    let mut parts = Vec::new();
                    let main = if name == "done" {
                        "時間です"
                    } else {
                        "00:00"
                    };
                    let write = |line: Line, text: &str| {
                        Part::text(
                            line.bounds,
                            part::Align::Center,
                            text,
                            line.size,
                            theme.text,
                        )
                    };
                    parts.extend(layout.main.map(|line| write(line, main)));
                    parts.extend(layout.bar.map(|bar| Part::fill(bar, theme.accent)));
                    parts.extend(layout.note.map(|line| write(line, "")));
                    for (command, bounds) in &layout.buttons {
                        let short = bounds.size.width.min(bounds.size.height);
                        assert!(
                            short >= MIN_BUTTON - px(0.01),
                            "{tile:?} {name} {command:?}"
                        );
                        assert_eq!(layout.at(bounds.center()), Some(*command));
                        parts.push(Part::plate(*bounds, theme.button, theme.radius));
                    }
                    check(&parts, tile, &theme);
                    let can_act = !layout.buttons.is_empty() || layout.whole.is_some();
                    assert!(can_act, "{tile:?} {name}");
                }
            }
        }
    }
}
