//! SVG を、要る大きさの絵にする。
//!
//! ほかから受け取った SVG を出すこともあるので、SVG の中から、ほかのファイルは読ませない。

use std::{
    fs,
    io::Cursor,
    path::Path,
    sync::{Arc, LazyLock},
};

use image::{ImageFormat, ImageReader};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{ImageHrefResolver, Options, Tree, decompress_svgz, fontdb::Database},
};

use super::{PIXELS, motion::Motion};
use crate::platform::{icon::Icon, picture::Plan};

/// 開く SVG の大きさの上限。バイト。
const LIMIT: usize = 10 * 1024 * 1024;

/// 圧縮した SVG の、圧縮したままの大きさの上限。バイト。
///
/// 広げる途中では止められない。gzip は 1000 倍ほどまで縮むので、広げても 300 MB に収まるようにする。
const PACKED: usize = 256 * 1024;

/// この PC のフォント。文字のある SVG を、初めて開いたときに調べる。
static FONTS: LazyLock<Arc<Database>> = LazyLock::new(|| {
    let mut fonts = Database::new();
    fonts.load_system_fonts();
    Arc::new(fonts)
});

/// `file` の絵と、その動き。`plan` には、もとの幅と高さを渡す。
///
/// 動くものなら、絵は、動き始めたときのもの。
pub fn read(file: &Path, plan: impl Fn([f32; 2]) -> Plan) -> Option<(Icon, Option<Motion>)> {
    if fs::metadata(file).ok()?.len() > LIMIT as u64 {
        log::warn!("SVG が大きすぎます");
        return None;
    }
    let svg = unpack(fs::read(file).ok()?)?;
    let motion = Motion::parse(&svg, measure);
    let moved = motion.as_ref().map(|motion| motion.write(Some(0.)));
    // 動きを書き直した絵が読めなければ、止まった絵を出す。
    if let Some(icon) = moved.and_then(|svg| draw(&svg, &plan)) {
        return Some((icon, motion));
    }
    Some((draw(&svg, plan)?, None))
}

/// 圧縮してあれば広げて、文字にする。
fn unpack(mut svg: Vec<u8>) -> Option<String> {
    if is_packed(&svg) {
        svg = match svg.len() <= PACKED {
            true => decompress_svgz(&svg).ok()?,
            false => Vec::new(),
        };
        if svg.is_empty() || svg.len() > LIMIT {
            log::warn!("圧縮した SVG が大きすぎます");
            return None;
        }
    }
    String::from_utf8(svg).ok()
}

fn is_packed(svg: &[u8]) -> bool {
    svg.starts_with(&[0x1f, 0x8b])
}

/// SVG の中に埋め込んだ画像を、開いてよいか。
fn is_fit(image: &[u8]) -> bool {
    // 中の SVG も、読む側が、上限なしで広げる。
    if is_packed(image) {
        return false;
    }
    match image::guess_format(image) {
        Ok(format @ (ImageFormat::Gif | ImageFormat::Png | ImageFormat::WebP)) => {
            let size = ImageReader::with_format(Cursor::new(image), format).into_dimensions();
            size.is_ok_and(|(width, height)| u64::from(width) * u64::from(height) <= PIXELS)
        }
        _ => true,
    }
}

/// 要素の、左、上、幅、高さ。
fn measure(svg: &str, ids: &[&str]) -> Vec<Option<[f64; 4]>> {
    let tree = parse(svg);
    let find = |id: &&str| {
        let bounds = tree.as_ref()?.node_by_id(id)?.bounding_box();
        let sides = [bounds.x(), bounds.y(), bounds.width(), bounds.height()];
        Some(sides.map(f64::from))
    };
    ids.iter().map(find).collect()
}

fn parse(svg: &str) -> Option<Tree> {
    let open = ImageHrefResolver::default_data_resolver();
    let mut options = Options {
        image_href_resolver: ImageHrefResolver {
            resolve_data: Box::new(move |kind, data, options| {
                is_fit(&data).then(|| open(kind, data, options)).flatten()
            }),
            resolve_string: Box::new(|_, _| None),
        },
        ..Options::default()
    };
    // フォントを調べるのは遅い。
    if svg.contains("<text") {
        options.fontdb = FONTS.clone();
    }
    Tree::from_str(svg, &options)
        .inspect_err(|_| log::warn!("SVG を読めません"))
        .ok()
}

pub fn draw(svg: &str, plan: impl FnOnce([f32; 2]) -> Plan) -> Option<Icon> {
    let tree = parse(svg)?;
    let own = [tree.size().width(), tree.size().height()];
    let Plan { scaled, crop, from } = plan(own);
    let mut pixmap = Pixmap::new(crop[0], crop[1])?;
    let place = Transform::from_scale(scaled[0] as f32 / own[0], scaled[1] as f32 / own[1])
        .post_translate(-(from[0] as f32), -(from[1] as f32));
    resvg::render(&tree, place, &mut pixmap.as_mut());
    let bgra = pixmap.pixels().iter().flat_map(|pixel| {
        let color = pixel.demultiply();
        [color.blue(), color.green(), color.red(), color.alpha()]
    });
    Some(Icon {
        width: crop[0],
        height: crop[1],
        bgra: bgra.collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    fn whole(own: [f32; 2]) -> Plan {
        let own = own.map(|side| side as u32);
        Plan {
            scaled: own,
            crop: own,
            from: [0, 0],
        }
    }

    fn svg(inside: &str) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="40" height="40">{inside}</svg>"#
        )
    }

    #[test]
    fn half_clear_color_keeps_its_own_color() {
        let half = svg(r##"<rect width="40" height="40" fill="#ff8000" fill-opacity="0.5"/>"##);
        let icon = draw(&half, whole).unwrap();
        let [blue, green, red, alpha] = icon.bgra[..4].try_into().unwrap();
        assert_eq!((blue, red), (0, 255));
        assert!(green.abs_diff(128) <= 1 && alpha.abs_diff(128) <= 1);
    }

    #[test]
    fn picture_is_cut_where_it_was_asked() {
        let half = svg(r##"<rect x="20" width="20" height="40" fill="#0000ff"/>"##);
        let cut = |_| Plan {
            scaled: [80, 80],
            crop: [20, 10],
            from: [30, 35],
        };
        let icon = draw(&half, cut).unwrap();
        assert_eq!((icon.width, icon.height), (20, 10));
        let alpha = |x: usize| icon.bgra[x * 4 + 3];
        assert_eq!((alpha(9), alpha(10)), (0, 255));
    }

    /// 同じ PC のほかのファイルを、見えないところで読ませない。
    #[test]
    fn other_files_are_never_read() {
        let dir = TestDir::new("vector-links");
        let other = dir.path().join("other.svg");
        let red = svg(r##"<rect width="40" height="40" fill="#ff0000"/>"##);
        fs::write(&other, red).unwrap();
        for link in [other.display().to_string(), "other.svg".into()] {
            let link = svg(&format!(
                r#"<image width="40" height="40" xlink:href="{link}"/>"#
            ));
            let file = dir.path().join("a.svg");
            fs::write(&file, link).unwrap();
            let (icon, _) = read(&file, whole).unwrap();
            assert!(icon.bgra.iter().all(|&value| value == 0));
        }
    }

    #[test]
    fn words_are_drawn_with_the_fonts_of_this_pc() {
        let words =
            svg(r#"<text x="0" y="30" font-size="30" font-family="Yu Gothic UI">絵</text>"#);
        let icon = draw(&words, whole).unwrap();
        assert!(icon.bgra.iter().any(|&value| value > 0));
    }

    #[test]
    fn packed_picture_inside_is_not_opened() {
        assert!(is_fit(b"<svg/>"));
        assert!(!is_fit(&[0x1f, 0x8b, 8, 0]));
        // 幅と高さが 65535 の GIF。
        let huge = [b"GIF89a".as_slice(), &[255, 255, 255, 255, 0, 0, 0]].concat();
        assert!(!is_fit(&huge));
    }

    #[test]
    fn packed_svg_is_opened_only_when_it_is_small() {
        // 圧縮しないまま包んだ gzip。中身は `<svg/>`。
        let small = "1f8b08000000000000ff010600f9ff3c7376672f3e";
        let byte = |at| u8::from_str_radix(&small[at..at + 2], 16).unwrap();
        let mut packed: Vec<u8> = (0..small.len()).step_by(2).map(byte).collect();
        // 終わりの、確かめるための数と、広げた大きさ。
        packed.extend(checksum(b"<svg/>").to_le_bytes());
        packed.extend(6_u32.to_le_bytes());
        assert_eq!(unpack(packed.clone()).as_deref(), Some("<svg/>"));
        packed.resize(PACKED + 1, 0);
        assert_eq!(unpack(packed), None);
        assert_eq!(unpack(b"<svg/>".to_vec()).as_deref(), Some("<svg/>"));
    }

    /// gzip の終わりに書く CRC-32。
    fn checksum(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0, |sum: u32, &byte| {
            (0..8).fold(sum ^ u32::from(byte), |sum, _| {
                (sum >> 1) ^ (0xedb8_8320 * (sum & 1))
            })
        })
    }
}
