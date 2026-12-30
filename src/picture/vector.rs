//! SVG を、要る大きさの絵にする。
//!
//! ほかから受け取った SVG を出すこともあるので、SVG の中から、ほかのファイルは読ませない。

use std::{
    fs,
    path::Path,
    sync::{Arc, LazyLock},
};

use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{ImageHrefResolver, Options, Tree, decompress_svgz, fontdb::Database},
};

use super::motion::Motion;
use crate::platform::{icon::Icon, picture::Plan};

/// 開く SVG の大きさの上限。バイト。
const LIMIT: u64 = 10 * 1024 * 1024;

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
    if fs::metadata(file).ok()?.len() > LIMIT {
        log::warn!("SVG が大きすぎます");
        return None;
    }
    let mut svg = fs::read(file).ok()?;
    if svg.starts_with(&[0x1f, 0x8b]) {
        svg = decompress_svgz(&svg).ok()?;
    }
    let motion = str::from_utf8(&svg).ok();
    let motion = motion.and_then(|svg| Motion::parse(svg, measure));
    let moved = motion.as_ref().map(|motion| motion.write(Some(0.)));
    // 動きを書き直した絵が読めなければ、止まった絵を出す。
    if let Some(icon) = moved.and_then(|svg| draw(svg.as_bytes(), &plan)) {
        return Some((icon, motion));
    }
    Some((draw(&svg, plan)?, None))
}

/// 要素の、左、上、幅、高さ。
fn measure(svg: &str, ids: &[&str]) -> Vec<Option<[f64; 4]>> {
    let tree = parse(svg.as_bytes());
    let find = |id: &&str| {
        let bounds = tree.as_ref()?.node_by_id(id)?.bounding_box();
        let sides = [bounds.x(), bounds.y(), bounds.width(), bounds.height()];
        Some(sides.map(f64::from))
    };
    ids.iter().map(find).collect()
}

fn parse(svg: &[u8]) -> Option<Tree> {
    let mut options = Options {
        image_href_resolver: ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            ..ImageHrefResolver::default()
        },
        ..Options::default()
    };
    // フォントを調べるのは遅い。
    if svg.windows(5).any(|part| part == b"<text") {
        options.fontdb = FONTS.clone();
    }
    Tree::from_data(svg, &options)
        .inspect_err(|_| log::warn!("SVG を読めません"))
        .ok()
}

pub fn draw(svg: &[u8], plan: impl FnOnce([f32; 2]) -> Plan) -> Option<Icon> {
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
        let icon = draw(half.as_bytes(), whole).unwrap();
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
        let icon = draw(half.as_bytes(), cut).unwrap();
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
        let icon = draw(words.as_bytes(), whole).unwrap();
        assert!(icon.bgra.iter().any(|&value| value > 0));
    }
}
