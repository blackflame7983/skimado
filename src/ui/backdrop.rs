//! ガラスの質感に使う、デスクトップの絵。
//!
//! タイルには、ぼかして明るさを整えたものを敷く。タイルとタイルの間は、ウィンドウを透明にして、本物の
//! デスクトップを見せる。

use std::{collections::HashMap, sync::Arc, time::Duration};

use gpui::{Bounds, Pixels, Point, RenderImage, Rgba, Size, Task};
use image::{Frame, RgbaImage, imageops};

use super::icons::pixels;
use crate::{
    platform::{icon::Icon, wallpaper::Mirror},
    surface::PhysRect,
    theme::Theme,
};

/// 受け取る絵の1画素が、モニターの何画素分か。
pub const SCALE: u32 = 4;
/// すりガラスの絵の1画素が、受け取る絵の何画素分か。ぼかすので、細かく作っても違いは見えない。
const COARSE: u32 = 3;
/// ぼかす幅。モニターの画素で、約 24。
const BLUR: f32 = 2.;
/// 鮮やかさ。ぼかすと色が混ざって、くすむ。
const VIVID: f32 = 1.4;
/// 明るすぎるか暗すぎる所が、この割合まで減るように、テーマの色を混ぜる。
const LEFT: f32 = 0.25;
/// タイルに敷く絵の1画素が、画面の何論理ピクセル分か。粗いと、絵の縁に、外の色が混ざる。
const PANE: f32 = 2.;

/// 動く壁紙を読み直す間隔。
const MOVING: Duration = Duration::from_secs(1);
/// 動きの小さい壁紙を読み直す間隔。
const SLOW: Duration = Duration::from_secs(2);
/// 止まっている壁紙が変わったかを、見に行く間隔。
const STILL: Duration = Duration::from_secs(5);
/// 別の壁紙に変わった直後の間隔。1度に変えず、続けて少しずつ近づける。
const CHANGING: Duration = Duration::from_millis(100);
/// 変わっていないとみなす、色の差の平均。0 から 255 まで。
const SAME: f32 = 0.5;
/// 動きが小さいとみなす、色の差の平均。
const LITTLE: f32 = 3.;
/// 別の壁紙に変わったとみなす、色の差の平均。
const OTHER: f32 = 8.;
/// 1度に近づける割合。
const STEP: f32 = 0.4;

/// ある時の、デスクトップの絵。
pub struct Scene {
    /// どのモニターの絵を、暗い配色と明るい配色のどちらに合わせたか。
    pub made_for: (PhysRect, bool),
    /// 受け取ったままの絵。
    plain: RgbaImage,
    /// ぼかして、上の文字が読める明るさにした絵。
    frosted: RgbaImage,
}

/// 今のデスクトップの絵と、それを受け取るもの。
#[derive(Default)]
pub struct Backdrop {
    /// モニターと、その中のドック。ドックが出ていなければ `None`。
    pub place: Option<(PhysRect, PhysRect)>,
    /// ガラスでないか、まだ届いていなければ `None`。
    pub scene: Option<Arc<Scene>>,
    /// ダッシュボードを開いたときの絵と、その全体を板に敷くもの。
    pub opened: Option<(Arc<Scene>, Arc<RenderImage>)>,
    /// 受け取り始めたときの、モニターと、板の色と、暗い配色か。
    pub made: Option<(PhysRect, Rgba, bool)>,
    /// 破棄すると、受け取るのをやめる。
    pub mirror: Option<Mirror>,
    pub receiving: Option<Task<()>>,
}

impl Backdrop {
    /// ダッシュボードを開いたか、閉じたことを知らせる。
    ///
    /// 開いている間は、開いたときの絵のままにする。ときどき変えると、コマ送りに見える。
    pub fn follow_panel(&mut self, is_open: bool) {
        match (is_open, &self.opened) {
            (false, _) => self.opened = None,
            (true, Some(_)) => {}
            (true, None) => {
                let opened = self.scene.clone();
                self.opened = opened.map(|scene| (scene.clone(), scene.board()));
            }
        }
    }
}

impl Scene {
    /// 全体を敷く板の絵。四方に、1画素ずつ広い。
    ///
    /// 引き伸ばした絵の縁には、絵の外の色が混ざる。縁の色を広げておき、画面の外に出す。
    fn board(&self) -> Arc<RenderImage> {
        let (width, height) = self.plain.dimensions();
        render(sample(
            &self.plain,
            [-1.; 2],
            [1.; 2],
            [width + 2, height + 2],
        ))
    }
}

/// `screen` のデスクトップを受け取る大きさ。
pub fn size(screen: PhysRect) -> [u32; 2] {
    [screen.width(), screen.height()].map(|side| (side as u32 / SCALE).max(COARSE))
}

/// 届いた絵から、`Scene` を作る。
pub struct Painter {
    screen: PhysRect,
    theme: Theme,
    /// 縮めた、今までの絵。
    seen: Option<RgbaImage>,
    /// 変わらなかった回数。
    still: u32,
}

impl Painter {
    pub fn new(screen: PhysRect, theme: Theme) -> Self {
        Self {
            screen,
            theme,
            seen: None,
            still: 0,
        }
    }

    /// `picture` が今までと違えば、新しい絵を返す。次に読むまでの時間も返す。
    pub fn paint(&mut self, picture: Icon) -> (Option<Scene>, Duration) {
        let plain = pixels(picture);
        let (width, height) = plain.dimensions();
        let small = imageops::thumbnail(&plain, width / COARSE, height / COARSE);
        let change = self.seen.as_ref().map(|seen| difference(seen, &small));
        if change.is_some_and(|change| change < SAME) {
            self.still += 1;
            // 動きの少ない壁紙もあるので、しばらくは、こまめに見る。
            let wait = if self.still < 10 { MOVING } else { STILL };
            return (None, wait);
        }
        self.still = 0;
        let seen = match self.seen.take() {
            // 急に変えると、ちらつく。
            Some(seen) => blended(seen, &small, STEP),
            None => small,
        };
        let frosted = frosted(&seen, &self.theme);
        self.seen = Some(seen);
        let wait = match change {
            Some(change) if change > OTHER => CHANGING,
            Some(change) if change < LITTLE => SLOW,
            _ => MOVING,
        };
        let scene = Scene {
            made_for: (self.screen, self.theme.is_dark()),
            plain,
            frosted,
        };
        (Some(scene), wait)
    }
}

/// 画素の色の差の平均。
fn difference(a: &RgbaImage, b: &RgbaImage) -> f32 {
    let sum: u64 = a
        .as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    // アルファは、いつも同じ。
    sum as f32 / (a.as_raw().len() as f32 * 0.75)
}

/// `from` を、`share` だけ `to` に近づける。
fn blended(mut from: RgbaImage, to: &RgbaImage, share: f32) -> RgbaImage {
    for (from, to) in from.iter_mut().zip(to.iter()) {
        let step = (f32::from(*to) - f32::from(*from)) * share;
        // 端数を捨てると、近づききらない。
        *from = (f32::from(*from) + step.signum() * step.abs().ceil()) as u8;
    }
    from
}

fn frosted(picture: &RgbaImage, theme: &Theme) -> RgbaImage {
    let mut image = imageops::fast_blur(picture, BLUR);
    let colors: Vec<_> = image.pixels().map(|pixel| vivid(color(pixel.0))).collect();
    let colors = theme.frosted(colors, LEFT);
    for (pixel, color) in image.pixels_mut().zip(colors) {
        // 青と赤を入れ替えた並びのまま、GPUI に渡す。
        let [b, g, r] = [color.b, color.g, color.r].map(|value| (value * 255.).round() as u8);
        pixel.0 = [b, g, r, 255];
    }
    image
}

fn color([b, g, r, _]: [u8; 4]) -> Rgba {
    let [r, g, b] = [r, g, b].map(|value| f32::from(value) / 255.);
    Rgba { r, g, b, a: 1. }
}

fn vivid(color: Rgba) -> Rgba {
    let gray = 0.3 * color.r + 0.59 * color.g + 0.11 * color.b;
    let [r, g, b] =
        [color.r, color.g, color.b].map(|value| (gray + (value - gray) * VIVID).clamp(0., 1.));
    Rgba { r, g, b, a: 1. }
}

fn render(image: RgbaImage) -> Arc<RenderImage> {
    Arc::new(RenderImage::new([Frame::new(image)]))
}

/// 画面の後ろに見える、デスクトップの絵。
#[derive(Clone)]
pub struct Behind {
    pub scene: Arc<Scene>,
    /// モニターの大きさ。
    pub screen: Size<Pixels>,
    /// モニターの左上から数えた、画面の場所。
    pub corner: Point<Pixels>,
}

/// タイルに敷く絵。絵が変わるまで、切り出したものを使い回す。
#[derive(Default)]
pub struct Panes {
    behind: Option<Behind>,
    /// 画面の中の場所ごとの絵。
    cut: HashMap<[i32; 4], Arc<RenderImage>>,
}

impl Panes {
    pub fn follow(&mut self, behind: Option<Behind>) {
        let is_same = match (&self.behind, &behind) {
            (Some(last), Some(new)) => {
                Arc::ptr_eq(&last.scene, &new.scene)
                    && (last.screen, last.corner) == (new.screen, new.corner)
            }
            (last, new) => last.is_none() && new.is_none(),
        };
        if !is_same {
            self.cut.clear();
            self.behind = behind;
        }
    }

    /// 画面の中の `bounds` の後ろにある絵。まだ届いていなければ `None`。
    pub fn at(&mut self, bounds: Bounds<Pixels>) -> Option<Arc<RenderImage>> {
        let Behind {
            scene,
            screen,
            corner,
        } = self.behind.as_ref()?;
        let sides = [
            bounds.left(),
            bounds.top(),
            bounds.size.width,
            bounds.size.height,
        ];
        let key = sides.map(|side| side.as_f32().round() as i32);
        let cut = || {
            let (width, height) = scene.frosted.dimensions();
            let share = [
                width as f32 / screen.width.as_f32(),
                height as f32 / screen.height.as_f32(),
            ];
            let from = bounds.origin + *corner;
            let from = [from.x.as_f32() * share[0], from.y.as_f32() * share[1]];
            let size = [bounds.size.width, bounds.size.height]
                .map(|side| (side.as_f32() / PANE).round().max(1.) as u32);
            render(sample(
                &scene.frosted,
                from,
                [
                    bounds.size.width.as_f32() * share[0] / size[0] as f32,
                    bounds.size.height.as_f32() * share[1] / size[1] as f32,
                ],
                size,
            ))
        };
        Some(self.cut.entry(key).or_insert_with(cut).clone())
    }
}

/// `image` の `from` から、1画素ごとに `step` ずつ進みながら、間の色を補って読む。
fn sample(
    image: &RgbaImage,
    from: [f32; 2],
    step: [f32; 2],
    [width, height]: [u32; 2],
) -> RgbaImage {
    // 前後の画素の番号と、後ろの画素の割合。端より外は、端の色にする。
    let places = |axis: usize, count: u32, last: u32| -> Vec<(u32, u32, f32)> {
        (0..count)
            .map(|index| {
                let at = from[axis] + (index as f32 + 0.5) * step[axis] - 0.5;
                let at = at.clamp(0., last as f32);
                let before = at as u32;
                (before, (before + 1).min(last), at.fract())
            })
            .collect()
    };
    let columns = places(0, width, image.width() - 1);
    let rows = places(1, height, image.height() - 1);
    let pixels: &[[u8; 4]] = image.as_raw().as_chunks().0;
    let line = |row: u32| &pixels[(row * image.width()) as usize..][..image.width() as usize];
    let mix = |from: f32, to: f32, share: f32| from + (to - from) * share;
    let mut upright = vec![[0_f32; 4]; image.width() as usize];
    let mut found = Vec::with_capacity((width * height * 4) as usize);
    for (top, bottom, down) in rows {
        // 縦に混ぜるのは、もとの画素の数だけで済む。横は、そのあとで混ぜる。
        for ((mixed, top), bottom) in upright.iter_mut().zip(line(top)).zip(line(bottom)) {
            *mixed = std::array::from_fn(|index| {
                mix(f32::from(top[index]), f32::from(bottom[index]), down)
            });
        }
        for &(left, right, over) in &columns {
            let (left, right) = (upright[left as usize], upright[right as usize]);
            let pixel: [u8; 4] =
                std::array::from_fn(|index| (mix(left[index], right[index], over) + 0.5) as u8);
            found.extend_from_slice(&pixel);
        }
    }
    RgbaImage::from_raw(width, height, found).expect("画素の数は、幅と高さの積")
}

#[cfg(test)]
mod tests {
    use std::iter;

    use gpui::{point, px, size};

    use super::*;
    use crate::config::{Colors, Look};

    const WIDTH: u32 = 480;
    const HEIGHT: u32 = 300;

    /// 左半分が `left`、右半分が `right` の絵。色は、青、緑、赤の順。
    fn halves(left: [u8; 3], right: [u8; 3]) -> Icon {
        let pixel = |index: u32| {
            let [b, g, r] = if index % WIDTH < WIDTH / 2 {
                left
            } else {
                right
            };
            [b, g, r, 255]
        };
        Icon {
            width: WIDTH,
            height: HEIGHT,
            bgra: (0..WIDTH * HEIGHT).flat_map(pixel).collect(),
        }
    }

    fn painter(colors: Colors) -> Painter {
        let screen = PhysRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1200,
        };
        Painter::new(screen, Theme::new(&Look::default().preset(colors)))
    }

    const BLUE: [u8; 3] = [200, 40, 10];
    const RED: [u8; 3] = [20, 20, 200];

    #[test]
    fn wallpaper_keeps_its_hues_behind_the_glass() {
        let (scene, _) = painter(Colors::Night).paint(halves(BLUE, RED));
        let frosted = scene.unwrap().frosted;
        assert_eq!(frosted.dimensions(), (WIDTH / COARSE, HEIGHT / COARSE));
        let [left, right] = [10, 150].map(|x| frosted.get_pixel(x, 50).0);
        assert!(left[0] > left[2] * 2, "左は青: {left:?}");
        assert!(right[2] > right[0] * 2, "右は赤: {right:?}");
    }

    #[test]
    fn any_wallpaper_becomes_as_dark_or_light_as_the_theme() {
        for (colors, wallpaper) in [
            (Colors::Night, [255; 3]),
            (Colors::Night, [0, 255, 255]),
            (Colors::Dawn, [0; 3]),
            (Colors::Dawn, [120, 0, 0]),
        ] {
            let mut painter = painter(colors);
            let (scene, _) = painter.paint(halves(wallpaper, wallpaper));
            for pixel in scene.unwrap().frosted.pixels() {
                let color = color(pixel.0);
                let settled = painter.theme.temper(color);
                let moved = (settled.r - color.r).abs() + (settled.g - color.g).abs();
                assert!(moved < 0.02, "{colors:?} {wallpaper:?}: {pixel:?}");
            }
        }
    }

    #[test]
    fn still_wallpaper_is_painted_once_and_looked_at_less_often() {
        let mut painter = painter(Colors::Night);
        let (first, wait) = painter.paint(halves(BLUE, RED));
        assert!(first.is_some() && wait == MOVING);
        let waits: Vec<_> = iter::repeat_with(|| painter.paint(halves(BLUE, RED)))
            .take(20)
            .map(|(scene, wait)| {
                assert!(scene.is_none());
                wait
            })
            .collect();
        assert_eq!((waits[0], waits[19]), (MOVING, STILL));
        // また動いたら、こまめに見る。
        let (scene, wait) = painter.paint(halves(RED, BLUE));
        assert!(scene.is_some() && wait == CHANGING);
    }

    #[test]
    fn another_wallpaper_comes_in_small_steps_and_settles() {
        let mut painter = painter(Colors::Night);
        let left = |scene: &Scene| scene.frosted.get_pixel(10, 50).0;
        let first = left(&painter.paint(halves(BLUE, BLUE)).0.unwrap());
        let mut steps = vec![first];
        while let (Some(scene), _) = painter.paint(halves(RED, RED)) {
            steps.push(left(&scene));
            assert!(steps.len() < 30, "近づききらない: {steps:?}");
        }
        assert!(steps.len() > 4, "一度に変わった: {steps:?}");
        let last = *steps.last().unwrap();
        let expected = left(
            &self::painter(Colors::Night)
                .paint(halves(RED, RED))
                .0
                .unwrap(),
        );
        for (found, expected) in last.iter().zip(expected) {
            assert!(found.abs_diff(expected) <= 2, "{last:?}");
        }
    }

    #[test]
    fn open_dashboard_keeps_its_picture_and_the_next_one_gets_a_new_picture() {
        let scene = |color| {
            let (scene, _) = painter(Colors::Night).paint(halves(color, color));
            scene.map(Arc::new)
        };
        let shown = |backdrop: &Backdrop| {
            let (_, board) = backdrop.opened.as_ref().unwrap();
            assert_eq!(board.size(0).width.0, WIDTH as i32 + 2, "1画素ずつ広い");
            <[u8; 4]>::try_from(&board.as_bytes(0).unwrap()[..4]).unwrap()
        };
        let mut backdrop = Backdrop::default();
        backdrop.follow_panel(true);
        assert!(backdrop.opened.is_none(), "まだ届いていない");
        backdrop.scene = scene(BLUE);
        backdrop.follow_panel(true);
        assert_eq!(shown(&backdrop)[..3], BLUE);
        // 開いている間に、壁紙が変わる。
        backdrop.scene = scene(RED);
        backdrop.follow_panel(true);
        assert_eq!(shown(&backdrop)[..3], BLUE);
        backdrop.follow_panel(false);
        backdrop.follow_panel(true);
        assert_eq!(shown(&backdrop)[..3], RED);
    }

    #[test]
    fn pane_is_the_part_behind_the_tile() {
        let (scene, _) = painter(Colors::Night).paint(halves(BLUE, RED));
        let scene = Arc::new(scene.unwrap());
        let behind = |corner| Behind {
            scene: scene.clone(),
            screen: size(px(1920.), px(1200.)),
            corner,
        };
        let mut panes = Panes::default();
        let tile = Bounds::new(point(px(16.), px(16.)), size(px(300.), px(200.)));
        assert!(panes.at(tile).is_none(), "まだ届いていない");
        // 右下の画面なら、同じ場所のタイルの後ろは赤い。
        for (corner, is_blue) in [
            (point(px(0.), px(960.)), true),
            (point(px(1400.), px(960.)), false),
        ] {
            panes.follow(Some(behind(corner)));
            let pane = panes.at(tile).unwrap();
            assert_eq!((pane.size(0).width.0, pane.size(0).height.0), (150, 100));
            let bytes = pane.as_bytes(0).unwrap();
            for pixel in bytes.as_chunks::<4>().0 {
                assert_eq!(pixel[0] > pixel[2], is_blue, "{pixel:?}");
            }
            assert!(Arc::ptr_eq(&pane, &panes.at(tile).unwrap()), "使い回す");
        }
    }
}
