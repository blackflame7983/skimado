//! 形も余白も違うアイコンを、同じ大きさの台に合わせる。
//!
//! 四角いアイコンは、それ自体を台とみなして、いっぱいに広げる。台に載せると、枠が二重に見える。

use std::sync::Arc;

use gpui::{
    AnyElement, IntoElement as _, ParentElement as _, Pixels, RenderImage, Rgba, Styled as _, div,
    img,
};
use image::{
    RgbaImage,
    imageops::{self, FilterType},
};

use super::{
    icons::{main_color, pixels},
    material,
    tile::glyph,
};
use crate::{platform::icon::Icon, theme::Theme};

/// 台の一辺に対する、上に載せる絵の長い辺。
pub const SHARE: f32 = 0.7;
/// 余白を除いた所の、この割合より多く塗られていれば、四角いアイコン。円は 0.79、角の丸い四角は
/// 0.95 くらいになる。
const SQUARE: f32 = 0.88;
/// 四角いアイコンの、短い辺と長い辺の比の下限。
const EVEN: f32 = 0.92;
/// 形を見分けるために読む大きさ。使う大きさで見分けると、置く所によって見せ方が変わる。
const SAMPLE: u32 = 256;
/// 余白の多い絵を、大きく読むときの上限。
const LARGEST: u32 = 512;

/// 台に合わせた絵。
pub struct Fitted {
    pub pixels: RgbaImage,
    /// もとの絵で、一番目立つ色。
    pub color: Option<Rgba>,
    /// 絵そのものを、台にするか。
    pub is_square: bool,
}

/// アイコンを、一辺が `side` の台に合わせる。`read` は、頼んだ大きさに近いアイコンを読む。
pub fn fit<E>(read: impl Fn(u32) -> Result<Icon, E>, side: u32) -> Result<Fitted, E> {
    let sample = read(SAMPLE)?;
    let color = main_color(&sample);
    let body = Body::of(&sample);
    let is_square = body.is_square();
    let wanted = match is_square {
        true => side,
        false => (side as f32 * SHARE).round() as u32,
    };
    // 余白の分だけ、大きく読む。小さく読んで引き伸ばすと、ぼける。
    let margin = sample.width.max(sample.height) as f32 / body.width.max(body.height) as f32;
    let icon = read(((wanted as f32 * margin).round() as u32).clamp(1, LARGEST))?;
    let pixels = match is_square {
        true => Body::of(&icon).cover(icon, wanted),
        false => Body::of(&icon).contain(icon, wanted),
    };
    Ok(Fitted {
        pixels,
        color,
        is_square,
    })
}

/// 余白を除いた、絵の描かれている所。
#[derive(Debug, Clone, Copy, PartialEq)]
struct Body {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
    /// 塗られている画素の割合。
    filled: f32,
}

impl Body {
    fn of(icon: &Icon) -> Self {
        let pixels: &[[u8; 4]] = icon.bgra.as_chunks().0;
        // 影や縁のぼかしは数えない。全体が半透明の絵もあるので、一番濃い所と比べる。
        let most = pixels.iter().map(|pixel| pixel[3]).max().unwrap_or(0);
        let is_drawn = |pixel: &[u8; 4]| pixel[3] >= (most / 2).max(1);
        let (mut left, mut right) = (icon.width, 0);
        let (mut top, mut bottom) = (icon.height, 0);
        let mut count = 0;
        for (y, row) in (0..).zip(pixels.chunks(icon.width as usize)) {
            for (x, _) in (0..).zip(row).filter(|(_, pixel)| is_drawn(pixel)) {
                (left, right) = (left.min(x), right.max(x + 1));
                (top, bottom) = (top.min(y), bottom.max(y + 1));
                count += 1;
            }
        }
        if count == 0 {
            // 何も描かれていない。
            (left, top) = (0, 0);
            (right, bottom) = (icon.width, icon.height);
        }
        let (width, height) = (right - left, bottom - top);
        Self {
            left,
            top,
            width,
            height,
            filled: count as f32 / (width * height) as f32,
        }
    }

    fn is_square(&self) -> bool {
        let [width, height] = [self.width, self.height].map(|side| side as f32);
        self.filled >= SQUARE && width.min(height) >= width.max(height) * EVEN
    }

    /// `icon` の余白を除き、一辺が `side` の四角を覆う。縦横比は変えずに、はみ出す分を切る。
    fn cover(&self, icon: Icon, side: u32) -> RgbaImage {
        let short = self.width.min(self.height);
        let left = self.left + (self.width - short) / 2;
        let top = self.top + (self.height - short) / 2;
        let body = imageops::crop_imm(&pixels(icon), left, top, short, short).to_image();
        resized(body, side, side)
    }

    /// `icon` の余白を除き、長い辺を `side` にする。
    fn contain(&self, icon: Icon, side: u32) -> RgbaImage {
        // 縁のぼかしも残す。
        let (left, top) = (self.left.saturating_sub(1), self.top.saturating_sub(1));
        let width = (self.left + self.width + 1).min(icon.width) - left;
        let height = (self.top + self.height + 1).min(icon.height) - top;
        let body = imageops::crop_imm(&pixels(icon), left, top, width, height).to_image();
        let share = side as f32 / width.max(height) as f32;
        let [width, height] =
            [width, height].map(|length| ((length as f32 * share).round() as u32).max(1));
        resized(body, width, height)
    }
}

/// 大きさを変える。アルファを掛けてから混ぜないと、透明な所の黒が、縁ににじむ。
fn resized(mut image: RgbaImage, width: u32, height: u32) -> RgbaImage {
    if image.dimensions() == (width, height) {
        return image;
    }
    let scale = |image: &mut RgbaImage, by: fn(u32, u32) -> u32| {
        for pixel in image.pixels_mut() {
            let [colors @ .., alpha] = &mut pixel.0;
            for color in colors {
                *color = by((*color).into(), (*alpha).into()).min(255) as u8;
            }
        }
    };
    scale(&mut image, |color, alpha| (color * alpha + 127) / 255);
    let mut image = imageops::resize(&image, width, height, FilterType::Triangle);
    scale(&mut image, |color, alpha| {
        (color * 255).checked_div(alpha).unwrap_or(0)
    });
    image
}

/// 一辺が `side` の台に載せた `picture`。`color` は、絵の一番目立つ色。
pub fn draw(picture: AnyElement, color: Option<Rgba>, side: Pixels, theme: &Theme) -> AnyElement {
    material::raised(div(), theme)
        .size(side)
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius(side, theme))
        .bg(theme.icon_plate(color))
        .child(picture)
        .into_any_element()
}

/// それ自体を台にする、一辺が `side` の `image`。
pub fn square(image: Arc<RenderImage>, side: Pixels, theme: &Theme) -> AnyElement {
    let picture = img(image).size(side).rounded(radius(side, theme));
    material::raised(div(), theme)
        .rounded(radius(side, theme))
        .child(picture)
        .into_any_element()
}

/// 一辺が `side` の台に載せた、絵の文字。
pub fn symbol(symbol: char, side: Pixels, theme: &Theme) -> AnyElement {
    draw(glyph(symbol, side * SHARE), None, side, theme)
}

/// 台の角の丸み。大きな丸みを選んでいても、円にはしない。
fn radius(side: Pixels, theme: &Theme) -> Pixels {
    theme.radius.min(side * 0.3)
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use super::*;

    /// 一辺が `size` の白い絵。左上を 0、右下を 1 とした位置の、`alpha` の濃さで塗る。
    fn icon(size: u32, alpha: impl Fn(f32, f32) -> u8) -> Icon {
        let at = |index: u32| (index as f32 + 0.5) / size as f32;
        let pixel = |index: u32| match alpha(at(index % size), at(index / size)) {
            // 透明な所の色は、黒いことが多い。
            0 => [0; 4],
            alpha => [255, 255, 255, alpha],
        };
        Icon {
            width: size,
            height: size,
            bgra: (0..size * size).flat_map(pixel).collect(),
        }
    }

    /// 中央に置いた、大きさが `width`×`height`、角の丸みが `radius` の四角。
    fn plate(width: f32, height: f32, radius: f32) -> impl Fn(f32, f32) -> u8 {
        move |x, y| {
            let past = |at: f32, side: f32| ((at - 0.5).abs() - (side / 2. - radius)).max(0.);
            match past(x, width).hypot(past(y, height)) <= radius {
                true => 255,
                false => 0,
            }
        }
    }

    fn fitted(alpha: impl Fn(f32, f32) -> u8, side: u32) -> Fitted {
        let Ok(fitted) = fit(|size| Ok::<_, Infallible>(icon(size, &alpha)), side);
        fitted
    }

    #[test]
    fn only_square_icons_become_the_plate_themselves() {
        let check = |name, alpha: &dyn Fn(f32, f32) -> u8, expected| {
            // どの大きさのタイルでも、同じ見せ方になる。
            for side in [36, 53, 92, 184] {
                let fitted = fitted(alpha, side);
                assert_eq!(fitted.is_square, expected, "{name} {side}");
                let (width, height) = fitted.pixels.dimensions();
                match expected {
                    true => assert_eq!((width, height), (side, side), "{name}"),
                    false => {
                        let wanted = (side as f32 * SHARE).round() as u32;
                        assert_eq!(width.max(height), wanted, "{name} {side}");
                    }
                }
            }
        };
        check("四角", &plate(1., 1., 0.), true);
        check("角の丸い四角", &plate(1., 1., 0.22), true);
        check("余白のある四角", &plate(0.76, 0.76, 0.17), true);
        check("少し横長の四角", &plate(0.9, 0.85, 0.1), true);
        check("円", &plate(1., 1., 0.5), false);
        check("小さな円", &plate(0.3, 0.3, 0.15), false);
        check("横長", &plate(1., 0.5, 0.), false);
        check("三角", &|x, y| if x < y { 255 } else { 0 }, false);
        check("薄い円", &|x, y| plate(0.8, 0.8, 0.4)(x, y) / 5, false);
        check("何もない絵", &|_, _| 0, false);
    }

    #[test]
    fn picture_smaller_than_asked_still_fills_its_share() {
        for (radius, side, expected) in [(0.5, 184, 129), (0.5, 40, 28), (0., 92, 92)] {
            let alpha = plate(1., 1., radius);
            let Ok(fitted) = fit(|_| Ok::<_, Infallible>(icon(32, &alpha)), side);
            assert_eq!(fitted.pixels.dimensions(), (expected, expected));
        }
    }

    #[test]
    fn transparent_surroundings_never_darken_the_edge() {
        for alpha in [plate(0.8, 0.8, 0.2), plate(0.8, 0.8, 0.4)] {
            for side in [40, 92, 184] {
                let Ok(fitted) = fit(|_| Ok::<_, Infallible>(icon(32, &alpha)), side);
                for pixel in fitted.pixels.pixels().filter(|pixel| pixel[3] > 20) {
                    assert!(pixel[0] > 240, "{side} {pixel:?}");
                }
            }
        }
    }

    #[test]
    fn long_side_of_a_nearly_square_picture_is_cut_not_squeezed() {
        // 左右の端の 3% ずつが、薄い絵。
        let alpha = |x: f32, y: f32| match (0.03..0.97).contains(&y) {
            true if (0.01..0.99).contains(&x) => 255,
            true => 200,
            false => 0,
        };
        let fitted = fitted(alpha, 94);
        assert!(fitted.is_square);
        let edge = fitted.pixels.get_pixel(0, 47);
        assert!(edge[3] > 240, "端は切れている: {edge:?}");
    }
}
