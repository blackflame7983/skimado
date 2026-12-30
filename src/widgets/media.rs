//! 再生中の曲を出して、操作するタイル。

use std::{slice, sync::Arc, time::SystemTime};

use gpui::{
    Bounds, Div, FontWeight, ParentElement as _, Pixels, Point, SharedString, Size, Styled as _,
    div, point, prelude::FluentBuilder as _, px, size,
};

use super::{
    part::{self, GROUP_GAP, MAX_NOTE, MIN_BUTTON},
    playhead::{Playhead, clock},
};
use crate::{
    platform::{
        icon::Icon,
        media::{MediaCommand, NowPlaying, Remote},
    },
    text,
    theme::Theme,
};

/// 再生中の曲と、描く絵。
#[derive(Clone, Default)]
pub struct Player {
    now: Option<(NowPlaying, Remote)>,
    /// 曲が変わった直後は、前の曲の絵。
    artwork: Option<Arc<Icon>>,
    pub playhead: Playhead,
}

impl Player {
    pub fn update(&mut self, now: Option<(NowPlaying, Remote)>) {
        let song = |now: &NowPlaying| (now.app_id.clone(), now.title.clone(), now.artist.clone());
        let next = now.as_ref().map(|(now, _)| now);
        let line = next.and_then(|now| now.timeline);
        let is_same = self.now().map(song) == next.map(song);
        self.playhead.follow(line, is_same, SystemTime::now());
        let shown = self.artwork.take();
        self.now = now;
        self.artwork = next_artwork(self.now(), shown);
    }

    pub fn now(&self) -> Option<&NowPlaying> {
        self.now.as_ref().map(|(now, _)| now)
    }

    pub fn remote(&self) -> Option<&Remote> {
        self.now.as_ref().map(|(_, remote)| remote)
    }

    /// アプリが使えると知らせている操作か。
    pub fn can(&self, command: MediaCommand) -> bool {
        self.now().is_some_and(|now| can(now, command))
    }

    pub fn artwork(&self) -> Option<&Arc<Icon>> {
        self.artwork.as_ref()
    }

    pub fn has_old_artwork(&self) -> bool {
        self.artwork.is_some() && self.now().is_some_and(|now| now.artwork.is_none())
    }

    pub fn drop_old_artwork(&mut self) {
        if self.has_old_artwork() {
            self.artwork = None;
        }
    }

    /// ボタンに描く、Segoe Fluent Icons の文字。
    pub fn symbol(&self, command: MediaCommand) -> char {
        match command {
            MediaCommand::Previous => '\u{F8AC}',
            MediaCommand::Toggle if self.now().is_some_and(|now| now.playing) => '\u{F8AE}',
            MediaCommand::Toggle => '\u{F5B0}',
            MediaCommand::Next => '\u{F8AD}',
        }
    }

    /// 曲名と歌手。`failure` があれば、代わりにそれを出す。
    ///
    /// `area` は書く場所の大きさ。`stacked` なら、1行だけのときも2行分の場所を使い、曲名の高さを
    /// そろえる。
    pub fn words(
        &self,
        failure: Option<&'static str>,
        area: Size<Pixels>,
        stacked: bool,
        theme: &Theme,
    ) -> Div {
        // `操作できません` が1行に、`曲の情報を読めません` が2行に、必ず収まる大きさにする。
        // `SMALL` は、ドックのタイルでの上限。
        const SMALL: Pixels = px(26.);
        let title = (area.height / 2.7)
            .min(area.width * 0.135)
            .clamp(px(12.), (area.height * 0.2).clamp(SMALL, px(40.)));
        let artist = (title * 0.73).max(px(12.));
        let line = |text: Pixels| (text * 1.35).ceil();
        let headline = || {
            div()
                .w_full()
                .text_size(title)
                .line_height(line(title))
                .font_weight(theme.strong)
        };
        let words = div()
            .w_full()
            .when(stacked, |words| words.min_h(line(title) + line(artist)));
        // 狭ければ、文節の間で折り返す。中身がないことを、中身より大きくは書かない。
        let notice = |phrases: [&'static str; 2]| {
            let size = title.min(MAX_NOTE);
            headline()
                .text_size(size)
                .line_height(line(size))
                .font_weight(FontWeight::NORMAL)
                .flex()
                .flex_wrap()
                .gap_x(theme.face.width(text::list::space(), size))
                .text_color(theme.muted)
                .children(phrases.map(|phrase| div().child(phrase)))
        };
        // 時刻を出す所のない大きさでも、どこへ動かすかがわかるようにする。
        let held = self.playhead.at(SystemTime::now());
        let held = held.filter(|_| self.playhead.is_held());
        let held = held.map(|(at, length)| format!("{} / {}", clock(at), clock(length)));
        match (failure, self.now().map(track)) {
            (Some(message), _) => words.child(headline().child(message)),
            (None, Some(Some((main, sub)))) => words
                .child(
                    headline()
                        .map(|headline| match title > SMALL {
                            // 2行と歌手を書いても、必ず収まる。
                            true => headline.line_clamp(2).text_ellipsis(),
                            false => headline.h(line(title)).truncate(),
                        })
                        .child(SharedString::from(main)),
                )
                .children((held.is_some() || !sub.is_empty()).then(|| {
                    div()
                        .w_full()
                        .h(line(artist))
                        .text_size(artist)
                        .line_height(line(artist))
                        .text_color(theme.muted)
                        .truncate()
                        .child(match held {
                            Some(held) => SharedString::from(held),
                            None => SharedString::from(sub),
                        })
                })),
            (None, Some(None)) => words.child(notice(text::media::unreadable())),
            (None, None) => words.child(notice(text::media::nothing())),
        }
    }
}

/// 大きく書く1行目と、その下の行。曲名も歌手もなければ `None`。
///
/// 片方しか渡さないことがあるアプリもあるので、歌手だけなら、歌手を1行目に上げる。
fn track(now: &NowPlaying) -> Option<(&str, &str)> {
    match (now.title.as_str(), now.artist.as_str()) {
        ("", "") => None,
        ("", artist) => Some((artist, "")),
        track => Some(track),
    }
}

fn can(now: &NowPlaying, command: MediaCommand) -> bool {
    match command {
        MediaCommand::Previous => now.can_previous,
        MediaCommand::Toggle => now.can_toggle,
        MediaCommand::Next => now.can_next,
    }
}

/// `now` が届いたあとに描く絵。`shown` は、それまで描いていた絵。
///
/// 曲が変わると、題名だけの知らせに続いて、絵のある知らせが届くことが多い。その間にアイコンを
/// 挟むとちらつくので、絵のない知らせでは前の絵を残す。いつ消すかは、呼び出し側が決める。
fn next_artwork(now: Option<&NowPlaying>, shown: Option<Arc<Icon>>) -> Option<Arc<Icon>> {
    now?.artwork.clone().or(shown)
}

/// 大きなタイルで、文字の下に置くボタンの高さの上限。縦長にしないで、残りを文字に回す。
const MAX_BUTTON_HEIGHT: Pixels = px(120.);
/// これより短い辺が長ければ、大きなタイル。厚さ 240px のドックのタイルは、これを超えない。
const LARGE: Pixels = px(208.);
/// 曲名と歌手を2行で書ける、一番小さい場所。
const MIN_WORDS: Size<Pixels> = size(px(100.), px(40.));
/// 曲名を約 10 文字書ける幅。これより狭くなるなら、絵を出さない。
const ROOMY: Pixels = px(260.);

/// 再生位置のバーの太さ。
const BAR: Pixels = px(4.);
/// バーと、曲名やボタンとの間。
const BAR_GAP: Pixels = px(4.);
/// バーの下に書く、時刻の行の高さ。
const TIMES: Pixels = px(24.);
/// 時刻の行を足しても、曲名と歌手をゆったり書ける高さ。
const TALL_WORDS: Pixels = px(120.);
/// 曲名と歌手を、いちばん小さい文字で書ける高さ。
const LOW_WORDS: Pixels = px(34.);

/// 再生位置の出し方。位置は、タイルの左上から数える。
#[derive(Debug, PartialEq)]
pub struct Track {
    /// バーを置いて残った、曲名と歌手を書く場所。
    pub words: Bounds<Pixels>,
    pub bar: Bounds<Pixels>,
    /// 経過した時間と、長さを書く行。大きなタイルだけにある。
    pub times: Option<Bounds<Pixels>>,
    /// なぞれる所。押しやすい高さを取れなければ `None`。
    pub reach: Option<Bounds<Pixels>>,
}

/// 絵の置き方。どれも左上の隅に、正方形で置く。
#[derive(Clone, Copy)]
enum Artwork {
    /// タイルの高さいっぱい。文字もボタンも、その右に並べる。
    WholeHeight,
    /// 文字と同じ高さ。ボタンは、絵の下にも広げる。大きなタイルだけで使う。
    BesideWords,
    Hidden,
}

/// 中身の並べ方。位置は、タイルの左上から数える。
#[derive(Debug, PartialEq)]
pub enum Layout {
    /// 全体が、再生と一時停止のボタン。
    Button,
    Parts {
        artwork: Option<Bounds<Pixels>>,
        /// 曲名と歌手を書く場所。
        words: Bounds<Pixels>,
        /// ボタンが文字の下にあるか。低いタイルでは、右にある。
        stacked: bool,
        buttons: Vec<(MediaCommand, Bounds<Pixels>)>,
    },
}

impl Layout {
    /// `tile` に収まるまで、絵、前と次、文字の順に省く。`has_artwork` でなければ、絵は初めから省く。
    pub fn fit(tile: Size<Pixels>, has_artwork: bool, theme: &Theme) -> Self {
        use MediaCommand::{Next, Previous, Toggle};
        let all = &[Previous, Toggle, Next][..];
        [
            (Artwork::WholeHeight, all),
            (Artwork::BesideWords, all),
            (Artwork::Hidden, all),
            (Artwork::Hidden, slice::from_ref(&Toggle)),
        ]
        .into_iter()
        .filter(|(artwork, _)| has_artwork || matches!(artwork, Artwork::Hidden))
        .find_map(|(artwork, commands)| Self::arrange(tile, artwork, commands, theme))
        .unwrap_or(Self::Button)
    }

    /// `commands` のボタンを並べる。押しにくいか、文字を書けないほど狭くなるなら `None`。
    fn arrange(
        tile: Size<Pixels>,
        artwork: Artwork,
        commands: &[MediaCommand],
        theme: &Theme,
    ) -> Option<Self> {
        let gap = theme.gap;
        let place = part::inner_for_buttons(tile, theme);
        let inner = place.size;
        let count = commands.len() as f32;
        let gaps = gap * (count - 1.);

        let is_large = tile.width.min(tile.height) > LARGE;
        let height = (inner.height * 0.49).max(MIN_BUTTON);
        let height = match is_large {
            true => height.min(MAX_BUTTON_HEIGHT),
            false => height,
        };
        // 低いタイルでは、文字を書けるように、ボタンとの間を詰める。
        let between = (inner.height - height - MIN_WORDS.height).clamp(gap, GROUP_GAP);
        let above = inner.height - between - height;
        let stacked = above >= MIN_WORDS.height;

        let (side, min_width) = match artwork {
            Artwork::WholeHeight => (inner.height, ROOMY),
            Artwork::BesideWords if is_large && stacked => (above, ROOMY),
            Artwork::BesideWords => return None,
            Artwork::Hidden => (Pixels::ZERO, MIN_WORDS.width),
        };
        let left = match artwork {
            Artwork::Hidden => Pixels::ZERO,
            _ => side + GROUP_GAP,
        };
        let width = inner.width - left;
        let (words, button) = if stacked {
            let row = match artwork {
                Artwork::BesideWords => inner.width,
                _ => width,
            };
            let button = size((row - gaps) / count, height);
            (size(width, above), button)
        } else {
            let rest = width - GROUP_GAP - gaps;
            // 正方形を、文字の幅が足りるまで細くする。
            let button = ((rest - ROOMY) / count).min(inner.height).max(MIN_BUTTON);
            let words = size(rest - button * count, inner.height);
            (words, size(button, inner.height))
        };
        if words.width < min_width || button.width < MIN_BUTTON || button.height < MIN_BUTTON {
            return None;
        }

        // ボタンは、右下の隅に寄せる。
        let start = place.bottom_right() - point(button.width * count + gaps, button.height);
        let step = point(button.width + gap, Pixels::ZERO);
        let corner = place.origin;
        Some(Self::Parts {
            artwork: (side > Pixels::ZERO).then(|| Bounds::new(corner, size(side, side))),
            words: Bounds::new(corner + point(left, Pixels::ZERO), words),
            stacked,
            buttons: commands
                .iter()
                .enumerate()
                .map(|(index, &command)| {
                    (command, Bounds::new(start + step * index as f32, button))
                })
                .collect(),
        })
    }

    /// 再生位置のバーを、曲名の下に置く。絵とボタンは動かさない。置けなければ `None`。
    pub fn track(&self) -> Option<Track> {
        let Self::Parts {
            words,
            stacked,
            buttons,
            ..
        } = self
        else {
            return None;
        };
        let bottom = words.bottom();
        // 曲名とボタンの間が広ければ、その中央に置く。
        let below = match stacked {
            true => buttons.first()?.1.top(),
            false => bottom,
        };
        let (bar_top, times) = match *stacked && words.size.height >= TALL_WORDS {
            true => (bottom - TIMES - BAR, Some(bottom - TIMES)),
            false if below - bottom >= BAR + BAR_GAP * 2. => ((bottom + below - BAR) / 2., None),
            false if *stacked => (below - BAR_GAP - BAR, None),
            false => (bottom - BAR, None),
        };
        let row = |top: Pixels, height: Pixels| {
            Bounds::new(point(words.left(), top), size(words.size.width, height))
        };
        let height = words.size.height.min(bar_top - BAR_GAP - words.top());
        // ボタンのすぐ上から、押しやすい高さまで。曲名の上のほうは、ページを払えるように残す。
        let top = (below - MIN_BUTTON).max(words.top());
        (height >= LOW_WORDS).then(|| Track {
            words: row(words.top(), height),
            bar: row(bar_top, BAR),
            times: times.map(|top| row(top, TIMES)),
            reach: (below - top >= MIN_BUTTON).then(|| row(top, below - top)),
        })
    }

    /// `position` にあるボタン。
    pub fn at(&self, position: Point<Pixels>) -> Option<MediaCommand> {
        match self {
            Self::Button => Some(MediaCommand::Toggle),
            Self::Parts { buttons, .. } => buttons
                .iter()
                .find(|(_, bounds)| bounds.contains(&position))
                .map(|&(command, _)| command),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MediaCommand::*, *};

    const ALL: [MediaCommand; 3] = [Previous, Toggle, Next];
    /// タイルとタイルの間。
    const GAP: Pixels = px(12.);

    fn fit(tile: Size<Pixels>, has_track: bool) -> Layout {
        Layout::fit(tile, has_track, &Theme::default())
    }

    /// 1920×240、12列2行のドックで、`columns` 列 `rows` 行を使うタイルの大きさ。
    fn tile(columns: f32, rows: f32) -> Size<Pixels> {
        let cell = size(px((1920. - 32. - 11. * 12.) / 12.), px(98.));
        size(
            (cell.width + GAP) * columns - GAP,
            (cell.height + GAP) * rows - GAP,
        )
    }

    fn now(artwork: Option<Arc<Icon>>) -> NowPlaying {
        NowPlaying {
            app_id: "Some.App".into(),
            icon: None,
            title: "曲".into(),
            artist: "歌手".into(),
            playing: true,
            can_previous: true,
            can_toggle: true,
            can_next: true,
            artwork,
            timeline: None,
        }
    }

    /// `layout` の絵、文字、ボタン。
    fn parts(layout: &Layout) -> Vec<Bounds<Pixels>> {
        match layout {
            Layout::Button => Vec::new(),
            Layout::Parts {
                artwork,
                words,
                buttons,
                ..
            } => artwork
                .iter()
                .chain([words])
                .chain(buttons.iter().map(|(_, bounds)| bounds))
                .copied()
                .collect(),
        }
    }

    #[test]
    fn smaller_tiles_drop_the_artwork_then_the_skip_buttons_then_the_words() {
        // 絵があるか、ボタンが文字の下にあるか、ボタンの数。
        for (columns, rows, expected) in [
            (5., 2., Some((true, true, 3))),
            (3., 2., Some((false, true, 3))),
            (2., 2., Some((false, true, 3))),
            (1., 2., Some((false, true, 1))),
            (5., 1., Some((true, false, 3))),
            (3., 1., Some((false, false, 3))),
            (2., 1., Some((false, false, 1))),
            (1., 1., None),
        ] {
            let shape = match fit(tile(columns, rows), true) {
                Layout::Button => None,
                Layout::Parts {
                    artwork,
                    stacked,
                    buttons,
                    ..
                } => Some((artwork.is_some(), stacked, buttons.len())),
            };
            assert_eq!(shape, expected, "[{columns}, {rows}]");
        }
    }

    /// 1段で高さ 140 px のタイル。文字とボタンの間を詰めれば、どれも入る。
    #[test]
    fn low_tiles_bring_the_buttons_closer_before_dropping_them() {
        for (width, has_artwork, count) in [(146., false, 1), (305., false, 3), (463., true, 3)] {
            let layout = fit(size(px(width), px(140.)), true);
            let Layout::Parts {
                artwork, buttons, ..
            } = layout
            else {
                panic!("文字とボタンに分かれない");
            };
            assert_eq!(
                (artwork.is_some(), buttons.len()),
                (has_artwork, count),
                "{width}"
            );
        }
    }

    /// 利用者が了承した見本と同じ寸法になる。
    #[test]
    fn agreed_tile_matches_the_mockup() {
        let layout = fit(tile(5., 2.), true);
        let rounded = parts(&layout)
            .into_iter()
            .map(|part| {
                [part.left(), part.top(), part.size.width, part.size.height]
                    .map(|length| length.as_f32().round())
            })
            .collect::<Vec<_>>();
        assert_eq!(
            rounded,
            [
                [12., 12., 184., 184.],
                [212., 12., 556., 78.],
                [212., 106., 180., 90.],
                [400., 106., 180., 90.],
                [588., 106., 180., 90.],
            ]
        );
    }

    #[test]
    fn only_tiles_larger_than_the_dock_limit_the_height_of_the_buttons() {
        for (width, height, expected) in [
            (938., 458., 120.), // ダッシュボードの 6×3
            (208., 381., 175.), // 左右のドックの、縦に長いタイル
        ] {
            let tile = size(px(width), px(height));
            let Layout::Parts { words, buttons, .. } = fit(tile, true) else {
                panic!("文字とボタンに分かれない");
            };
            let button = buttons[0].1.size.height;
            assert_eq!(button.as_f32().round(), expected);
            let theme = Theme::default();
            let rest = part::inner(tile, &theme).size.height - GROUP_GAP - button;
            assert_eq!(words.size.height, rest);
        }
    }

    /// ダッシュボードの 4×3 のタイル。高さいっぱいの絵を置くと、文字の幅が足りない。
    #[test]
    fn large_tile_too_narrow_for_tall_artwork_puts_it_beside_the_words() {
        let layout = fit(size(px(621.), px(458.)), true);
        let Layout::Parts {
            artwork: Some(artwork),
            words,
            buttons,
            ..
        } = &layout
        else {
            panic!("絵がない");
        };
        assert_eq!(artwork.size, size(px(274.), px(274.)));
        assert_eq!(words.size, size(px(283.), px(274.)));
        assert_eq!(words.top(), artwork.top());
        assert_eq!(buttons[0].1.left(), artwork.left());
        assert_eq!(buttons[2].1.right(), words.right());
    }

    #[test]
    fn buttons_span_the_tile_when_nothing_is_playing() {
        let Layout::Parts {
            artwork,
            words,
            buttons,
            ..
        } = fit(tile(5., 2.), false)
        else {
            panic!("文字とボタンに分かれない");
        };
        let padding = Theme::default().padding;
        assert_eq!((artwork, words.left()), (None, padding));
        assert_eq!(buttons[0].1.left(), padding);
    }

    #[test]
    fn parts_fit_the_tile_without_overlapping_and_every_button_is_large_enough() {
        let mut arranged = 0;
        for width in (10..2000).step_by(7) {
            for height in (10..700).step_by(9) {
                for has_track in [true, false] {
                    let tile = size(px(width as f32), px(height as f32));
                    let layout = fit(tile, has_track);
                    let Layout::Parts { buttons, .. } = &layout else {
                        continue;
                    };
                    arranged += 1;
                    for (_, button) in buttons {
                        let side = button.size.width.min(button.size.height);
                        assert!(side >= MIN_BUTTON, "{tile:?} {button:?}");
                    }
                    let parts = parts(&layout);
                    for (index, part) in parts.iter().enumerate() {
                        assert!(
                            part.left() >= px(0.)
                                && part.top() >= px(0.)
                                && part.right() <= tile.width + px(0.01)
                                && part.bottom() <= tile.height + px(0.01),
                            "{tile:?} {part:?}"
                        );
                        let mut others = parts[..index].iter();
                        assert!(
                            others.all(|other| !part.intersects(other)),
                            "{tile:?} {part:?}"
                        );
                    }
                }
            }
        }
        assert!(arranged > 10_000, "{arranged}");
    }

    #[test]
    fn bar_fits_under_the_words_without_moving_the_rest() {
        let mut found = [0; 3];
        for width in (10..2000).step_by(13) {
            for height in (10..700).step_by(9) {
                let tile = size(px(width as f32), px(height as f32));
                let layout = fit(tile, true);
                let Some(track) = layout.track() else {
                    continue;
                };
                let Layout::Parts { words, buttons, .. } = &layout else {
                    panic!("曲名のないタイルにバーがある");
                };
                let below = buttons.iter().map(|(_, button)| button);
                let rows = [Some(track.words), Some(track.bar), track.times];
                let rows: Vec<_> = rows.into_iter().flatten().collect();
                for (index, row) in rows.iter().enumerate() {
                    assert!(
                        row.left() >= px(0.) && row.right() <= tile.width,
                        "{tile:?}"
                    );
                    assert!(row.bottom() <= tile.height, "{tile:?}");
                    let mut others = rows[..index].iter().chain(below.clone());
                    assert!(
                        others.all(|other| !row.intersects(other)),
                        "{tile:?} {track:?}"
                    );
                }
                assert_eq!(track.words.origin, words.origin);
                if let Some(reach) = track.reach {
                    assert!(reach.size.height >= MIN_BUTTON, "{tile:?}");
                    assert!(reach.contains(&track.bar.center()), "{tile:?}");
                    assert!(below.clone().all(|button| !reach.intersects(button)));
                }
                found[0] += 1;
                found[1] += usize::from(track.times.is_some());
                found[2] += usize::from(track.reach.is_none());
            }
        }
        assert!(found.iter().all(|&count| count > 100), "{found:?}");
        assert_eq!(fit(tile(1., 1.), true).track(), None);
    }

    /// 5×2 では、曲名の大きさを変えずに、ボタンとの間に入る。
    #[test]
    fn bar_of_the_usual_tile_goes_between_the_words_and_the_buttons() {
        let layout = fit(tile(5., 2.), true);
        let Layout::Parts { words, .. } = &layout else {
            panic!("文字とボタンに分かれない");
        };
        let track = layout.track().unwrap();
        assert_eq!((track.words, track.times), (*words, None));
        assert_eq!(track.reach.unwrap().size.height, MIN_BUTTON);
    }

    #[test]
    fn only_the_buttons_respond_to_the_finger() {
        let layout = fit(tile(5., 2.), true);
        let Layout::Parts {
            artwork,
            words,
            buttons,
            ..
        } = &layout
        else {
            panic!("文字とボタンに分かれない");
        };
        assert_eq!(
            [0, 1, 2].map(|index| layout.at(buttons[index].1.center())),
            ALL.map(Some)
        );
        assert_eq!(layout.at(words.center()), None);
        assert_eq!(layout.at(artwork.unwrap().center()), None);
        let gap = point(buttons[0].1.right() + GAP / 2., buttons[0].1.center().y);
        assert_eq!(layout.at(gap), None);

        let small = fit(tile(1., 1.), true);
        assert_eq!(small.at(point(px(1.), px(1.))), Some(Toggle));
    }

    #[test]
    fn each_command_follows_what_the_app_allows() {
        let all = now(None);
        assert_eq!(ALL.map(|command| can(&all, command)), [true; 3]);
        for (now, expected) in [
            (
                NowPlaying {
                    can_previous: false,
                    ..now(None)
                },
                [false, true, true],
            ),
            (
                NowPlaying {
                    can_toggle: false,
                    ..now(None)
                },
                [true, false, true],
            ),
            (
                NowPlaying {
                    can_next: false,
                    ..now(None)
                },
                [true, true, false],
            ),
        ] {
            assert_eq!(ALL.map(|command| can(&now, command)), expected);
        }
        let nothing = Player::default();
        assert_eq!(ALL.map(|command| nothing.can(command)), [false; 3]);
    }

    #[test]
    fn whatever_the_app_tells_about_the_track_comes_first() {
        for (title, artist, expected) in [
            ("曲", "歌手", Some(("曲", "歌手"))),
            ("曲", "", Some(("曲", ""))),
            ("", "歌手", Some(("歌手", ""))),
            ("", "", None),
        ] {
            let now = NowPlaying {
                title: title.into(),
                artist: artist.into(),
                ..now(None)
            };
            assert_eq!(track(&now), expected);
        }
    }

    #[test]
    fn old_artwork_stays_only_until_the_next_one_arrives() {
        let picture = |color| {
            Arc::new(Icon {
                width: 1,
                height: 1,
                bgra: vec![color; 4],
            })
        };
        let (old, new) = (picture(1), picture(2));
        let title_only = next_artwork(Some(&now(None)), Some(old.clone()));
        assert_eq!(title_only, Some(old));
        let complete = now(Some(new.clone()));
        assert_eq!(next_artwork(Some(&complete), title_only), Some(new.clone()));
        assert_eq!(next_artwork(Some(&now(None)), None), None, "初めての曲");
        assert_eq!(next_artwork(None, Some(new)), None, "アプリが閉じた");
    }
}
