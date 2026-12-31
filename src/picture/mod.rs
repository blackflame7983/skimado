//! `picture` のタイルに出す画像を選び、タイルの大きさの絵にする。ウィンドウも `App` も使わない。
//!
//! 時間がかかるので、どれもバックグラウンドのスレッドから呼ぶ。画像の場所と名前は、ログに出さない。

mod album;
mod motion;
mod reel;
mod vector;

use std::{
    hash::{DefaultHasher, Hash, Hasher as _},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use motion::Motion;
use reel::Reel;

use crate::{
    config::{Fit, Picture},
    platform::{
        icon::Icon,
        picture::{self, Plan},
    },
    text,
};

/// 1回で試すファイルの数。壊れた画像ばかりのフォルダーで、読み続けないようにする。
const TRIES: usize = 20;
/// 自分で読む画像の、もとの画素の数の上限。
const PIXELS: u64 = 4096 * 4096;

/// 出す画像の頼み方。
#[derive(Clone)]
pub struct Ask {
    pub picture: Picture,
    /// 前に出した画像。
    pub last: Option<PathBuf>,
    pub step: Step,
    /// 混ぜる順を決める値。
    pub seed: u64,
    /// タイルの幅と高さ。物理ピクセル。
    pub size: [u32; 2],
    /// 画面の倍率。
    pub scale: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// 前の画像のまま。なければ、最初のもの。
    Stay,
    Next,
    /// この印の画像。なければ、`Stay` と同じ。
    To(u64),
}

pub struct Shown {
    pub file: PathBuf,
    /// 順に出せる画像の数。
    pub count: usize,
    pub pixels: Icon,
    pub moving: Option<Moving>,
}

/// 画像を出せない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// 選んだファイルかフォルダーがない。
    Missing,
    /// フォルダーに画像がない。
    Empty,
    /// 画像が、クラウドにしかない。
    Remote,
    /// 開けないか、画像ではない。
    Unreadable,
}

impl Trouble {
    /// タイルに書く文。長い順。
    pub fn lines(self) -> [&'static str; 2] {
        match self {
            Self::Missing => [text::picture::not_found(), text::picture::none()],
            Self::Empty => [text::picture::folder_empty(), text::picture::none()],
            Self::Remote => [text::picture::not_downloaded(), text::picture::none()],
            Self::Unreadable => [
                text::picture::unreadable_picture(),
                text::picture::unreadable(),
            ],
        }
    }
}

/// ドックと設定画面のどちらで計算しても、同じになる値。0 にはならない。
fn mark(of: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    of.hash(&mut hasher);
    hasher.finish().max(1)
}

/// 画像のファイルの印。場所や名前は、ここからはわからない。
pub fn mark_of(file: &Path) -> u64 {
    mark(file)
}

/// 同じ画像を同じ順に出すタイルの印。
pub fn mark_of_all(picture: &Picture) -> u64 {
    mark((&picture.path, picture.shuffle))
}

/// `ask` の画像を読む。読めないものは飛ばす。
pub fn show(ask: &Ask) -> Result<Shown, Trouble> {
    let path = ask.picture.path.as_deref().ok_or(Trouble::Missing)?;
    let album = album::read(path).map_err(|_| Trouble::Missing)?;
    let count = album.files.len();
    if count == 0 {
        return Err(match album.has_remote {
            true => Trouble::Remote,
            false => Trouble::Empty,
        });
    }
    let seed = ask.picture.shuffle.then_some(ask.seed);
    let mut files = album::after(album.files, ask.last.as_deref(), seed);
    let asked = match ask.step {
        Step::To(asked) => files.iter().position(|file| mark_of(file) == asked),
        Step::Stay | Step::Next => None,
    };
    if let Some(asked) = asked {
        files.rotate_left(asked);
    } else if ask.step != Step::Next && files.last() == ask.last.as_ref() {
        files.rotate_right(1);
    }
    let mut files = files.into_iter().take(TRIES);
    let found = files.find_map(|file| {
        let (pixels, source) = render(&file, ask)?;
        let moving = source.map(|source| Moving {
            source,
            ask: ask.clone(),
        });
        Some(Shown {
            file,
            count,
            pixels,
            moving,
        })
    });
    found.ok_or(Trouble::Unreadable)
}

fn render(file: &Path, ask: &Ask) -> Option<(Icon, Option<Source>)> {
    let is_vector = file
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"));
    if is_vector {
        let (pixels, motion) = vector::read(file, |own| ask.plan_vector(own))?;
        return Some((ask.finish(pixels), motion.map(Source::Vector)));
    }
    let own = ask.clone();
    if let Some((pixels, reel)) = Reel::open(file, move |size| own.plan_photo(size)) {
        return Some((ask.finish(pixels), Some(Source::Reel(reel))));
    }
    // 理由の文に、場所や名前は入らない。
    let pixels = picture::read(file, |own| ask.plan_photo(own))
        .inspect_err(|error| log::warn!("画像を読めません: {}", error.code()));
    Some((ask.finish(pixels.ok()?), None))
}

impl Ask {
    fn plan_vector(&self, own: [f32; 2]) -> Plan {
        let own = own.map(|side| side * self.scale);
        plan(own, self.size, self.picture.fit, self.picture.align, true)
    }

    fn plan_photo(&self, own: [u32; 2]) -> Plan {
        let Picture { fit, align, .. } = self.picture;
        // 模様の大きさは、SVG と同じく、画面の倍率に合わせる。
        let scale = if fit == Fit::Repeat { self.scale } else { 1. };
        plan(
            own.map(|side| side as f32 * scale),
            self.size,
            fit,
            align,
            false,
        )
    }

    fn finish(&self, pixels: Icon) -> Icon {
        match self.picture.fit {
            Fit::Repeat => repeat(&pixels, self.size),
            Fit::Cover | Fit::Contain => pixels,
        }
    }
}

/// 動く SVG を描き直す間隔。
const FRAME: Duration = Duration::from_millis(33);

/// SVG を描くのにかかった時間の、この倍は休む。重い SVG で、CPU を使い続けないようにする。
const REST: u32 = 4;

/// 動く画像と、その大きさ。
pub struct Moving {
    source: Source,
    ask: Ask,
}

enum Source {
    Vector(Motion),
    Reel(Reel),
}

impl Moving {
    /// 動き始めてから `time` 秒の絵と、次を描くまでの長さ。SVG でなければ、`time` によらず、次のコマ。
    pub fn draw(&self, time: f64) -> Option<(Icon, Duration)> {
        let start = Instant::now();
        let (pixels, wait) = match &self.source {
            Source::Vector(motion) => {
                let svg = motion.write(Some(time));
                let pixels = vector::draw(&svg, |own| self.ask.plan_vector(own))?;
                (pixels, FRAME.max(start.elapsed() * (REST + 1)))
            }
            Source::Reel(reel) => reel.next()?,
        };
        Some((self.ask.finish(pixels), wait))
    }

    /// これより先は、もう変わらない時刻。秒。
    pub fn end(&self) -> f64 {
        match &self.source {
            Source::Vector(motion) => motion.end,
            Source::Reel(_) => f64::INFINITY,
        }
    }
}

/// もとの大きさが `own` の絵を、`tile` のタイルに合わせる大きさ。
///
/// 写真は、読むときには拡大しない。足りない分は、描くときに広げる。
fn plan(own: [f32; 2], tile: [u32; 2], fit: Fit, align: [u8; 2], can_grow: bool) -> Plan {
    let ratios = [0, 1].map(|side| tile[side] as f32 / own[side].max(f32::MIN_POSITIVE));
    let share = match fit {
        Fit::Cover => ratios[0].max(ratios[1]),
        Fit::Contain => ratios[0].min(ratios[1]),
        // 大きな絵でも、繰り返しだとわかるように、短い辺に2つは入れる。
        Fit::Repeat => (tile[0].min(tile[1]) as f32 / 2. / own[0].max(own[1])).min(1.),
    };
    let full = share;
    let share = if can_grow { share } else { share.min(1.) };
    let scaled = own.map(|side| (side * share).round().max(1.) as u32);
    let crop = match fit {
        // 拡大しないときも、タイルと同じ形に切る。
        Fit::Cover => [0, 1].map(|side| {
            let shown = (tile[side] as f32 * share / full).round() as u32;
            shown.clamp(1, scaled[side])
        }),
        Fit::Contain | Fit::Repeat => scaled,
    };
    let from = [0, 1].map(|side| (scaled[side] - crop[side]) * u32::from(align[side]) / 100);
    Plan { scaled, crop, from }
}

/// `cell` を、左上から並べて `size` を埋める。
fn repeat(cell: &Icon, size: [u32; 2]) -> Icon {
    let [width, height] = size.map(|side| side as usize);
    let row_bytes = cell.width as usize * 4;
    let rows: Vec<_> = cell.bgra.chunks_exact(row_bytes).collect();
    let mut bgra = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        bgra.extend(rows[y % rows.len()].iter().cycle().take(width * 4));
    }
    Icon {
        width: size[0],
        height: size[1],
        bgra,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{config::CENTER, test_dir::TestDir};

    const RED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="#ff0000"/></svg>"##;

    fn ask(path: &Path, fit: Fit) -> Ask {
        Ask {
            picture: Picture {
                path: Some(path.to_owned()),
                fit,
                align: CENTER,
                every: 600,
                shuffle: false,
            },
            last: None,
            step: Step::Stay,
            seed: 0,
            size: [80, 60],
            scale: 1.,
        }
    }

    fn trouble(ask: &Ask) -> Option<Trouble> {
        show(ask).err()
    }

    #[test]
    fn picture_covers_or_fits_the_tile_and_is_never_enlarged_while_reading() {
        let tile = [200, 100];
        for (own, fit, can_grow, scaled, crop) in [
            ([4000., 3000.], Fit::Cover, false, [200, 150], [200, 100]),
            ([4000., 3000.], Fit::Contain, false, [133, 100], [133, 100]),
            ([3000., 4000.], Fit::Cover, false, [200, 267], [200, 100]),
            ([40., 40.], Fit::Cover, false, [40, 40], [40, 20]),
            ([40., 40.], Fit::Cover, true, [200, 200], [200, 100]),
            ([40., 40.], Fit::Contain, true, [100, 100], [100, 100]),
            ([24., 24.], Fit::Repeat, true, [24, 24], [24, 24]),
            ([512., 256.], Fit::Repeat, true, [50, 25], [50, 25]),
            // 細長い絵でも、なくならない。
            ([10000., 1.], Fit::Contain, false, [200, 1], [200, 1]),
        ] {
            let plan = plan(own, tile, fit, CENTER, can_grow);
            let from = [0, 1].map(|side| (scaled[side] - crop[side]) / 2);
            assert_eq!(plan, Plan { scaled, crop, from }, "{own:?} {fit:?}");
        }
    }

    #[test]
    fn covering_picture_is_cut_at_the_chosen_place() {
        for (own, align, from) in [
            ([4000., 3000.], [50, 0], [0, 0]),
            ([4000., 3000.], [0, 100], [0, 50]),
            ([4000., 1000.], [25, 50], [50, 0]),
        ] {
            let plan = plan(own, [200, 100], Fit::Cover, align, false);
            assert_eq!(plan.from, from, "{own:?} {align:?}");
        }
    }

    #[test]
    fn pattern_fills_the_tile_from_the_top_left() {
        let cell = Icon {
            width: 2,
            height: 1,
            bgra: [[1; 4], [2; 4]].concat(),
        };
        let filled = repeat(&cell, [3, 2]);
        assert_eq!((filled.width, filled.height), (3, 2));
        let row = [[1; 4], [2; 4], [1; 4]].concat();
        assert_eq!(filled.bgra, [row.clone(), row].concat());
    }

    #[test]
    fn folder_is_shown_in_order_without_the_broken_ones() {
        let dir = TestDir::new("picture-folder");
        let path = dir.path();
        for (name, text) in [
            ("1.svg", RED),
            ("2.svg", "こわれた"),
            ("3.png", "x"),
            ("4.svg", RED),
        ] {
            fs::write(path.join(name), text).unwrap();
        }
        let mut ask = ask(path, Fit::Cover);
        let mut seen = Vec::new();
        for step in [Step::Stay, Step::Stay, Step::Next, Step::Next] {
            ask.step = step;
            let shown = show(&ask).unwrap_or_else(|trouble| panic!("{trouble:?}"));
            assert_eq!(shown.count, 4);
            assert_eq!([shown.pixels.width, shown.pixels.height], ask.size);
            assert_eq!(shown.pixels.bgra[..4], [0, 0, 255, 255]);
            seen.push(shown.file.file_name().unwrap().to_owned());
            ask.last = Some(shown.file);
        }
        assert_eq!(seen, ["1.svg", "1.svg", "4.svg", "1.svg"]);
    }

    #[test]
    fn picture_with_the_asked_mark_is_shown() {
        let dir = TestDir::new("picture-marked");
        let path = dir.path();
        for name in ["1.svg", "2.svg", "3.svg"] {
            fs::write(path.join(name), RED).unwrap();
        }
        let mut ask = ask(path, Fit::Cover);
        ask.last = Some(path.join("2.svg"));
        ask.step = Step::To(mark_of(&path.join("3.svg")));
        assert_eq!(show(&ask).ok().unwrap().file, path.join("3.svg"));
        // 消えたファイルの印なら、前のまま。
        ask.step = Step::To(1);
        assert_eq!(show(&ask).ok().unwrap().file, path.join("2.svg"));
    }

    #[test]
    fn reason_is_told_when_there_is_nothing_to_show() {
        let dir = TestDir::new("picture-trouble");
        let path = dir.path();
        assert_eq!(
            trouble(&ask(&path.join("a.png"), Fit::Cover)),
            Some(Trouble::Missing)
        );
        assert_eq!(trouble(&ask(path, Fit::Cover)), Some(Trouble::Empty));
        fs::write(path.join("a.png"), "x").unwrap();
        assert_eq!(trouble(&ask(path, Fit::Cover)), Some(Trouble::Unreadable));
        assert_eq!(
            trouble(&ask(&path.join("a.png"), Fit::Repeat)),
            Some(Trouble::Unreadable)
        );
    }

    #[test]
    fn moving_svg_is_drawn_at_any_time_in_the_size_of_the_tile() {
        let dir = TestDir::new("picture-moving");
        let file = dir.path().join("a.svg");
        let moved = RED.replace(
            "/></svg>",
            r#"><animate attributeName="x" dur="2s" values="0;20"/></rect></svg>"#,
        );
        fs::write(&file, moved).unwrap();
        for fit in [Fit::Cover, Fit::Contain, Fit::Repeat] {
            let ask = ask(&file, fit);
            let shown = show(&ask).ok().unwrap();
            let moving = shown.moving.unwrap();
            assert_eq!(moving.end(), 2.);
            let (icon, _) = moving.draw(1.5).unwrap();
            assert_eq!(icon.width, shown.pixels.width, "{fit:?}");
            assert_eq!(icon.bgra.len(), shown.pixels.bgra.len(), "{fit:?}");
            // 右へ動いたので、左の端は空く。
            assert_eq!((shown.pixels.bgra[3], icon.bgra[3]), (255, 0), "{fit:?}");
        }
        fs::write(&file, RED).unwrap();
        assert!(show(&ask(&file, Fit::Cover)).ok().unwrap().moving.is_none());
    }
}
