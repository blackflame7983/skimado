//! 起動先や画像ファイルから読んだアイコン。

use std::{borrow::Cow, collections::HashMap, mem, sync::Arc};

use gpui::{
    AnyElement, AppContext as _, Context, Hsla, IntoElement as _, Pixels, RenderImage, Rgba, Size,
    Styled as _, Task, div, img, px,
};
use image::{
    Frame, RgbaImage,
    imageops::{self, FilterType},
};

use super::{
    plate::{self, Fitted},
    tile::glyph,
};
use crate::{
    config::{self, Action, Button, IconStyle},
    platform::icon::{self, Icon},
    theme::Theme,
};

/// アイコンを取り出せないときに出す、「開く」を表す絵。
const GENERIC: char = '\u{E8A7}';

/// アイコンを出す画面。読み終えると、描き直される。
pub trait HasIcons: Sized + 'static {
    fn icons(&mut self) -> &mut Icons;
}

/// 読むもと、一辺の物理ピクセル、台に合わせたものか。
type Key = (String, u32, bool);

/// ページを切り替えても読み直さないように、読んだものを残す。
#[derive(Default)]
pub struct Icons {
    /// 読んだときの、ドックかダッシュボードの大きさ、タイルの間、倍率。
    fitted: Option<(Size<Pixels>, Pixels, f32)>,
    loaded: HashMap<Key, IconImage>,
    /// 大きさが合わなくなったアイコン。合うものを読み終えるまで、代わりに出す。
    outgrown: HashMap<(String, bool), IconImage>,
    /// 最後に描いた曲の絵。
    artwork: Option<Arc<Icon>>,
    /// `artwork` を、一辺の物理ピクセルごとに縮めたもの。
    shrunk: HashMap<u32, Arc<RenderImage>>,
}

pub enum IconImage {
    /// 破棄すると、読むのをやめる。
    Loading {
        _task: Task<()>,
    },
    Ready {
        /// 最後の `Arc` を破棄すると、GPUI がアトラスからも消す。
        image: Arc<RenderImage>,
        /// 一番目立つ色。すべて透明なら `None`。
        color: Option<Rgba>,
        /// 絵そのものを、台にするか。台に合わせていなければ `false`。
        is_square: bool,
    },
    Unavailable,
}

impl IconImage {
    fn is_read(&self) -> bool {
        !matches!(self, Self::Loading { .. })
    }
}

impl Icons {
    /// 置く場所の大きさ、タイルの間、倍率のどれかが変わっていたら、アイコンを読み直させる。
    pub fn fit(&mut self, area: Size<Pixels>, gap: Pixels, scale: f32) {
        let fitted = Some((area, gap, scale));
        if self.fitted == fitted {
            return;
        }
        self.fitted = fitted;
        self.shrunk.clear();
        let mut last = mem::take(&mut self.outgrown);
        for ((source, _, is_fitted), image) in self.loaded.drain() {
            let key = (source, is_fitted);
            let image = match image {
                // 続けて変わると、読み終える前に、次の大きさになる。
                IconImage::Loading { .. } => last.remove(&key),
                image => Some(image),
            };
            if let Some(image) = image {
                self.outgrown.insert(key, image);
            }
        }
    }

    /// 最後に `fit` に渡された倍率。
    pub fn scale(&self) -> f32 {
        self.fitted.map_or(1., |(.., scale)| scale)
    }

    /// 作り直す画面に渡す。読みかけのものは、新しい画面が読み直す。
    pub fn hand_over(&mut self) -> Self {
        let mut icons = mem::take(self);
        icons.loaded.retain(|_, image| image.is_read());
        icons
    }

    /// 一辺が `side` の、`button` の絵。`theme` に合わせて、台に載せる。
    pub fn styled<T: HasIcons>(
        &mut self,
        button: &Button,
        side: Pixels,
        scale: f32,
        theme: &Theme,
        cx: &Context<T>,
    ) -> Option<AnyElement> {
        if theme.icons == IconStyle::Plain {
            return self.picture(button, side, scale, cx);
        }
        let (pixels, side) = snap(side, scale);
        let source = match Source::of(button)? {
            Source::Glyph(symbol) => return Some(plate::symbol(symbol, side, theme)),
            Source::File(source) => source,
        };
        Some(match self.find(&source, pixels, true, cx) {
            IconImage::Loading { .. } => div().size(side).into_any_element(),
            IconImage::Unavailable => plate::symbol(GENERIC, side, theme),
            IconImage::Ready {
                image,
                is_square: true,
                ..
            } => plate::square(image.clone(), side, theme),
            IconImage::Ready { image, color, .. } => {
                // 読み終えるまで代わりに出す絵は、画素の数が違う。
                let (_, long) = snap(side * plate::SHARE, scale);
                let [width, height] = [image.size(0).width.0, image.size(0).height.0];
                let [width, height] =
                    [width, height].map(|length| long * length as f32 / width.max(height) as f32);
                let picture = img(image.clone()).w(width).h(height);
                plate::draw(picture.into_any_element(), *color, side, theme)
            }
        })
    }

    /// 一辺が `side` の、`button` の絵。アイコンを読み終えるまでは、空けておく。
    pub fn picture<T: HasIcons>(
        &mut self,
        button: &Button,
        side: Pixels,
        scale: f32,
        cx: &Context<T>,
    ) -> Option<AnyElement> {
        let source = match Source::of(button)? {
            Source::Glyph(symbol) => return Some(glyph(symbol, side)),
            Source::File(source) => source,
        };
        let (pixels, side) = snap(side, scale);
        Some(match self.get(&source, pixels, cx) {
            IconImage::Loading { .. } => div().size(side).into_any_element(),
            IconImage::Ready { image, .. } => img(image.clone()).size(side).into_any_element(),
            IconImage::Unavailable => glyph(GENERIC, side),
        })
    }

    /// 一辺が `size` のアイコン。まだ読んでいなければ、バックグラウンドで読み始める。
    pub fn get<T: HasIcons>(&mut self, source: &str, size: u32, cx: &Context<T>) -> &IconImage {
        self.find(source, size, false, cx)
    }

    /// `is_fitted` なら、一辺が `size` の台に合わせたもの。
    fn find<T: HasIcons>(
        &mut self,
        source: &str,
        size: u32,
        is_fitted: bool,
        cx: &Context<T>,
    ) -> &IconImage {
        let key = (source.to_owned(), size, is_fitted);
        if !self.loaded.contains_key(&key) {
            let reading = Self::start(key.clone(), cx);
            self.loaded.insert(key.clone(), reading);
        }
        let image = &self.loaded[&key];
        if image.is_read() {
            return image;
        }
        self.stand_in(source, is_fitted).unwrap_or(image)
    }

    fn start<T: HasIcons>(key: Key, cx: &Context<T>) -> IconImage {
        let image = cx.background_spawn({
            let (source, size, is_fitted) = key.clone();
            async move { load(&source, size, is_fitted) }
        });
        IconImage::Loading {
            _task: cx.spawn(async move |screen, cx| {
                let image = image.await;
                // 失敗するのは、画面がなくなったときだけ。
                let _ = screen.update(cx, |screen, cx| {
                    let icons = screen.icons();
                    icons.outgrown.remove(&(key.0.clone(), key.2));
                    icons.loaded.insert(key, image);
                    cx.notify();
                });
            }),
        }
    }

    /// 大きさの違う `source` のアイコン。
    fn stand_in(&self, source: &str, is_fitted: bool) -> Option<&IconImage> {
        let same = |(other, _, fitted): &Key| other == source && *fitted == is_fitted;
        let others = self.loaded.iter().filter(|(key, _)| same(key));
        others
            .map(|(_, image)| image)
            .find(|image| image.is_read())
            .or_else(|| self.outgrown.get(&(source.to_owned(), is_fitted)))
    }

    /// 一辺が `size` の正方形に置く曲の絵と、それを描く幅と高さ。
    pub fn artwork(&mut self, artwork: &Arc<Icon>, size: u32) -> (Arc<RenderImage>, [u32; 2]) {
        // 再生の状態だけが変わったときも、絵は読み直されて届くので、中身で比べる。
        if self.artwork.as_ref() != Some(artwork) {
            self.artwork = Some(artwork.clone());
            self.shrunk.clear();
        }
        let image = self.shrunk.entry(size);
        let area = whole(artwork, size);
        let image = image.or_insert_with(|| render_image(cover(Icon::clone(artwork), area)));
        (image.clone(), area)
    }
}

/// 画素が1対1で並ぶ、`side` に一番近い大きさ。物理ピクセルと、論理ピクセルで返す。
pub fn snap(side: Pixels, scale: f32) -> (u32, Pixels) {
    let pixels = (side * scale).as_f32().round().max(1.);
    (pixels as u32, px(pixels / scale))
}

/// 一辺が `size` の正方形の中で、`artwork` を切らずに描く幅と高さ。
///
/// 動画の横長の絵は、端の文字や人が切れないように、全体を出す。ほとんど正方形なら、曲ごとに大きさが
/// 変わって見えないように、少し切って正方形にする。
fn whole(artwork: &Icon, size: u32) -> [u32; 2] {
    const NEARLY_SQUARE: f64 = 1.1;
    let sides = [artwork.width, artwork.height].map(f64::from);
    let longest = sides[0].max(sides[1]);
    if longest <= sides[0].min(sides[1]) * NEARLY_SQUARE {
        return [size; 2];
    }
    sides.map(|side| (f64::from(size) * side / longest).round().max(1.) as u32)
}

/// `area` を覆う大きさまで縮める。拡大はしない。
///
/// GPUI に縮めさせると、絵の中の細い線が途切れる。
fn cover(icon: Icon, area: [u32; 2]) -> RgbaImage {
    let shrink = |to: u32, from: u32| f64::from(to) / f64::from(from);
    let shrink = shrink(area[0], icon.width).max(shrink(area[1], icon.height));
    let [width, height] =
        [icon.width, icon.height].map(|side| (f64::from(side) * shrink).round() as u32);
    let pixels = pixels(icon);
    if shrink >= 1. {
        return pixels;
    }
    imageops::resize(&pixels, width, height, FilterType::Triangle)
}

pub fn pixels(icon: Icon) -> RgbaImage {
    RgbaImage::from_raw(icon.width, icon.height, icon.bgra).expect("画素の数は、幅と高さの積")
}

/// GPUI は、青と赤を入れ替えた並びのまま受け取る。
pub fn render_image(pixels: RgbaImage) -> Arc<RenderImage> {
    Arc::new(RenderImage::new([Frame::new(pixels)]))
}

/// `button` の絵を取り出すもと。
enum Source<'a> {
    Glyph(char),
    File(Cow<'a, str>),
}

impl<'a> Source<'a> {
    /// 絵のないボタンなら `None`。
    fn of(button: &'a Button) -> Option<Self> {
        Some(match (&button.icon, &button.action) {
            (config::Icon::Glyph(symbol), _) => Self::Glyph(*symbol),
            (config::Icon::File(path), _) => Self::File(path.to_string_lossy()),
            (config::Icon::Target, Some(Action::Launch { path, .. })) => Self::File(path.into()),
            (config::Icon::Target | config::Icon::None, _) => return None,
        })
    }
}

fn load(source: &str, size: u32, is_fitted: bool) -> IconImage {
    let read = |size| icon::load(source, size);
    let fitted = match is_fitted {
        true => plate::fit(read, size),
        false => read(size).map(|icon| Fitted {
            color: main_color(&icon),
            pixels: pixels(icon),
            is_square: false,
        }),
    };
    match fitted {
        Ok(fitted) => IconImage::Ready {
            color: fitted.color,
            image: render_image(fitted.pixels),
            is_square: fitted.is_square,
        },
        Err(error) => {
            log::warn!("{source} のアイコンを取り出せません: {error}");
            IconImage::Unavailable
        }
    }
}

/// `icon` で一番目立つ色。灰色だけの絵なら、その平均。すべて透明なら `None`。
///
/// 全部を平均すると、色の多いアイコンが濁った色になる。色相で分けて、一番多いところだけを平均する。
pub fn main_color(icon: &Icon) -> Option<Rgba> {
    const HUES: usize = 12;
    // 鮮やかさの合計と、それを掛けた赤、緑、青の合計。
    let mut hues = [(0_f32, [0_f32; 3]); HUES];
    let mut opaque = 0.;
    let mut all = [0_f32; 3];
    for &[b, g, r, a] in icon.bgra.as_chunks().0 {
        let [r, g, b, a] = [r, g, b, a].map(|value| f32::from(value) / 255.);
        let weight = a * (r.max(g).max(b) - r.min(g).min(b));
        let hue = Hsla::from(Rgba { r, g, b, a: 1. }).h * HUES as f32;
        let (total, sum) = &mut hues[hue as usize % HUES];
        *total += weight;
        for ((sum, all), value) in sum.iter_mut().zip(&mut all).zip([r, g, b]) {
            *sum += value * weight;
            *all += value * a;
        }
        opaque += a;
    }
    let (total, sum) = hues.into_iter().max_by(|(a, _), (b, _)| a.total_cmp(b))?;
    if opaque == 0. {
        return None;
    }
    // 縁の色のにじみだけなら、灰色とみなす。
    let [r, g, b] = match total > opaque * 0.02 {
        true => sum.map(|sum| sum / total),
        false => all.map(|sum| sum / opaque),
    };
    Some(Rgba { r, g, b, a: 1. })
}

#[cfg(test)]
mod tests {
    use super::{
        super::tile::tests::{DOCK, GAP},
        *,
    };

    #[test]
    fn artwork_is_shrunk_to_cover_the_area_but_never_enlarged() {
        for (width, height, area, expected) in [
            (256, 144, [72, 72], (128, 72)),
            (144, 256, [72, 72], (72, 128)),
            (256, 144, [128, 72], (128, 72)),
            (64, 48, [184, 138], (64, 48)),
        ] {
            let pixel = [1, 2, 3, 255];
            let icon = Icon {
                width,
                height,
                bgra: pixel.repeat((width * height) as usize),
            };
            let covered = cover(icon, area);
            assert_eq!(covered.dimensions(), expected);
            assert!(covered.pixels().all(|covered| covered.0 == pixel));
        }
    }

    #[test]
    fn wide_and_tall_artwork_is_shown_whole() {
        for (width, height, expected) in [
            // Chrome が渡す、YouTube の動画の絵。
            (150, 83, [236, 131]),
            (83, 150, [131, 236]),
            (120, 90, [236, 177]),
            (300, 300, [236, 236]),
            (300, 290, [236, 236]),
            (256, 1, [236, 1]),
        ] {
            let artwork = Icon {
                width,
                height,
                bgra: Vec::new(),
            };
            assert_eq!(whole(&artwork, 236), expected, "{width}x{height}");
        }
    }

    #[test]
    fn main_color_never_mixes_hues_and_is_gray_only_without_them() {
        const WHITE: [u8; 4] = [255; 4];
        const BLACK: [u8; 4] = [0, 0, 0, 255];
        const BLUE: [u8; 4] = [240, 100, 20, 255];
        const RED: [u8; 4] = [20, 20, 220, 255];
        const CLEAR: [u8; 4] = [0, 255, 0, 0];
        let main = |parts: &[([u8; 4], usize)]| {
            let pixels: Vec<[u8; 4]> = parts
                .iter()
                .flat_map(|&(pixel, count)| vec![pixel; count])
                .collect();
            main_color(&Icon {
                width: pixels.len() as u32,
                height: 1,
                bgra: pixels.into_flattened(),
            })
            .map(|color| [color.b, color.g, color.r].map(|value| (value * 255.).round() as u8))
        };
        assert_eq!(main(&[(WHITE, 90), (BLUE, 10)]), Some([240, 100, 20]));
        assert_eq!(main(&[(RED, 40), (BLUE, 60)]), Some([240, 100, 20]));
        assert_eq!(main(&[(CLEAR, 90), (RED, 10)]), Some([20, 20, 220]));
        assert_eq!(main(&[(WHITE, 100)]), Some([255; 3]));
        assert_eq!(main(&[(WHITE, 50), (BLACK, 50)]), Some([128; 3]));
        let blurred = main(&[(BLACK, 99), (BLUE, 1)]);
        assert_eq!(blurred, Some([2, 1, 0]), "縁のにじみ");
        assert_eq!(main(&[(CLEAR, 100)]), None);
    }

    const APP: &str = r"C:\app.exe";

    /// 一辺が 80 の `APP` のアイコンを読んだところ。
    fn icons() -> Icons {
        let mut icons = Icons::default();
        icons.fit(DOCK, GAP, 1.);
        icons
            .loaded
            .insert((APP.into(), 80, false), IconImage::Unavailable);
        icons
    }

    fn loading() -> IconImage {
        IconImage::Loading {
            _task: Task::ready(()),
        }
    }

    #[test]
    fn icons_are_kept_until_the_dock_the_gap_or_the_scale_changes() {
        for (dock, gap, scale, kept) in [
            (DOCK, GAP, 1., 1),
            (DOCK, GAP, 1.5, 0),
            (DOCK, px(4.), 1., 0),
            (DOCK.map(|side| side * 2.), GAP, 1., 0),
        ] {
            let mut icons = icons();
            icons.fit(dock, gap, scale);
            assert_eq!(icons.loaded.len(), kept, "{dock:?} {gap} {scale}");
        }
    }

    #[test]
    fn last_icon_stands_in_until_the_new_size_is_read() {
        let mut icons = icons();
        // 読み終える前に、続けて変わる。
        for gap in [4., 5., 6.] {
            icons.fit(DOCK, px(gap), 1.);
            assert!(icons.stand_in(APP, false).is_some(), "{gap}");
            icons
                .loaded
                .insert((APP.into(), gap as u32, false), loading());
        }
        assert!(icons.stand_in(r"C:\other.exe", false).is_none());
        assert!(icons.stand_in(APP, true).is_none(), "台に合わせたもの");
    }

    #[test]
    fn rebuilt_screen_takes_over_only_the_icons_already_read() {
        let mut last = icons();
        last.loaded
            .insert((r"C:\other.exe".into(), 80, false), loading());
        let icons = last.hand_over();
        assert_eq!(icons.loaded.len(), 1);
        assert!(
            icons.stand_in(APP, false).is_some(),
            "大きさが変わったタイルの分"
        );
    }
}
