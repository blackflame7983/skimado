//! `picture` のタイルに出す画像を選び、タイルの大きさの絵にする。ウィンドウも `App` も使わない。
//!
//! 時間がかかるので、どれもバックグラウンドのスレッドから呼ぶ。画像の場所と名前は、ログに出さない。

mod album;
mod vector;

use std::path::PathBuf;

use crate::{
    config::{Fit, Picture},
    platform::{
        icon::Icon,
        picture::{self, Plan},
    },
};

/// 1回で試すファイルの数。壊れた画像ばかりのフォルダーで、読み続けないようにする。
const TRIES: usize = 20;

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
}

pub struct Shown {
    pub file: PathBuf,
    /// 順に出せる画像の数。
    pub count: usize,
    pub pixels: Icon,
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
            Self::Missing => ["画像が見つかりません", "画像なし"],
            Self::Empty => ["フォルダーに画像がありません", "画像なし"],
            Self::Remote => ["画像が、この PC にまだありません", "画像なし"],
            Self::Unreadable => ["画像を読めません", "読めません"],
        }
    }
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
    if ask.step == Step::Stay && files.last() == ask.last.as_ref() {
        files.rotate_right(1);
    }
    let mut files = files.into_iter().take(TRIES);
    let found = files.find_map(|file| {
        let pixels = render(&file, ask)?;
        Some(Shown {
            file,
            count,
            pixels,
        })
    });
    found.ok_or(Trouble::Unreadable)
}

fn render(file: &std::path::Path, ask: &Ask) -> Option<Icon> {
    let (fit, size) = (ask.picture.fit, ask.size);
    let is_vector = file
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"));
    let pixels = match is_vector {
        true => vector::read(file, |own| {
            plan(own.map(|side| side * ask.scale), size, fit, true)
        }),
        false => {
            // 模様の大きさは、SVG と同じく、画面の倍率に合わせる。
            let scale = if fit == Fit::Repeat { ask.scale } else { 1. };
            let own = |own: [u32; 2]| plan(own.map(|side| side as f32 * scale), size, fit, false);
            // 理由の文に、場所や名前は入らない。
            picture::read(file, own)
                .inspect_err(|error| log::warn!("画像を読めません: {}", error.code()))
                .ok()
        }
    }?;
    Some(match fit {
        Fit::Repeat => repeat(&pixels, size),
        Fit::Cover | Fit::Contain => pixels,
    })
}

/// もとの大きさが `own` の絵を、`tile` のタイルに合わせる大きさ。
///
/// 写真は、読むときには拡大しない。足りない分は、描くときに広げる。
fn plan(own: [f32; 2], tile: [u32; 2], fit: Fit, can_grow: bool) -> Plan {
    let ratios = [0, 1].map(|side| tile[side] as f32 / own[side].max(f32::MIN_POSITIVE));
    let share = match fit {
        Fit::Cover => ratios[0].max(ratios[1]),
        Fit::Contain => ratios[0].min(ratios[1]),
        // 大きな絵でも、繰り返しだとわかるように、短い辺に2つは入れる。
        Fit::Repeat => (tile[0].min(tile[1]) as f32 / 2. / own[0].max(own[1])).min(1.),
    };
    let share = if can_grow { share } else { share.min(1.) };
    let scaled = own.map(|side| (side * share).round().max(1.) as u32);
    let crop = match fit {
        Fit::Cover => [0, 1].map(|side| scaled[side].min(tile[side].max(1))),
        Fit::Contain | Fit::Repeat => scaled,
    };
    Plan { scaled, crop }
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
    use std::{fs, path::Path};

    use super::*;
    use crate::test_dir::TestDir;

    const RED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="#ff0000"/></svg>"##;

    fn ask(path: &Path, fit: Fit) -> Ask {
        Ask {
            picture: Picture {
                path: Some(path.to_owned()),
                fit,
                every: 10,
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
            ([40., 40.], Fit::Cover, false, [40, 40], [40, 40]),
            ([40., 40.], Fit::Cover, true, [200, 200], [200, 100]),
            ([40., 40.], Fit::Contain, true, [100, 100], [100, 100]),
            ([24., 24.], Fit::Repeat, true, [24, 24], [24, 24]),
            ([512., 256.], Fit::Repeat, true, [50, 25], [50, 25]),
            // 細長い絵でも、なくならない。
            ([10000., 1.], Fit::Contain, false, [200, 1], [200, 1]),
        ] {
            let plan = plan(own, tile, fit, can_grow);
            assert_eq!(plan, Plan { scaled, crop }, "{own:?} {fit:?}");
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
}
