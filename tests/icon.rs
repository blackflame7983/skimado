//! `skimado.ico` と `assets/store/` の画像が、`assets/icon/` の絵と合っているかを確かめる。
//!
//! 絵を直したら、`cargo test --test icon -- --ignored` で作り直す。

use std::{collections::BTreeMap, fs, path::Path};

use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{Options, Tree},
};

const ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");
/// 縁がにじまないように、画素にそろえて描いた絵の大きさ。ほかの大きさは、最後の絵から作る。
const DRAWN: [u32; 8] = [16, 20, 24, 32, 36, 40, 48, 64];
const LARGEST: u32 = 256;
/// Windows が、画面の明るさごとに別の画像を求める。片方がないと、アイコンの後ろに板を敷く。
const THEMES: [&str; 3] = ["", "_altform-unplated", "_altform-lightunplated"];

/// 一辺が `canvas` の透明な画像のまん中に、一辺が `size` の絵を置いた PNG。
fn picture(size: u32, canvas: u32) -> Vec<u8> {
    let drawn = if DRAWN.contains(&size) { size } else { 64 };
    let svg = fs::read(format!("{ASSETS}/icon/{drawn}.svg")).unwrap();
    let tree = Tree::from_data(&svg, &Options::default()).unwrap();
    let mut pixmap = Pixmap::new(canvas, canvas).unwrap();
    let (scale, margin) = (size as f32 / drawn as f32, (canvas - size) as f32 / 2.);
    let place = Transform::from_scale(scale, scale).post_translate(margin, margin);
    resvg::render(&tree, place, &mut pixmap.as_mut());
    pixmap.encode_png().unwrap()
}

fn ico(sizes: &[u32]) -> Vec<u8> {
    let pictures: Vec<_> = sizes.iter().map(|&size| picture(size, size)).collect();
    let mut file = [0_u16, 1, sizes.len() as u16]
        .map(u16::to_le_bytes)
        .concat();
    let mut start = file.len() + 16 * sizes.len();
    for (&size, png) in sizes.iter().zip(&pictures) {
        // 256 は、0 と書く決まり。
        file.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        file.extend(
            [png.len(), start]
                .map(|value| (value as u32).to_le_bytes())
                .concat(),
        );
        start += png.len();
    }
    file.extend(pictures.concat());
    file
}

/// `assets/` からの場所と、入っているはずの中身。
fn files() -> BTreeMap<String, Vec<u8>> {
    let sizes = [&DRAWN[..], &[LARGEST]].concat();
    let mut files = BTreeMap::from([("skimado.ico".into(), ico(&sizes))]);
    let mut add = |name: String, png| files.insert(format!("store/{name}.png"), png);
    for size in sizes {
        for theme in THEMES {
            add(
                format!("Square44x44Logo.targetsize-{size}{theme}"),
                picture(size, size),
            );
        }
    }
    for scale in [100, 125, 150, 200, 400] {
        let at = |size: u32| size * scale / 100;
        add(
            format!("Square44x44Logo.scale-{scale}"),
            picture(at(44), at(44)),
        );
        add(
            format!("Square150x150Logo.scale-{scale}"),
            picture(at(100), at(150)),
        );
        add(format!("StoreLogo.scale-{scale}"), picture(at(50), at(50)));
    }
    files
}

#[test]
fn pictures_match_the_drawings() {
    let old: Vec<_> = files()
        .into_iter()
        .filter(|(name, bytes)| fs::read(Path::new(ASSETS).join(name)).ok().as_ref() != Some(bytes))
        .map(|(name, _)| name)
        .collect();
    assert!(
        old.is_empty(),
        "絵と合いません。`cargo test --test icon -- --ignored` で作り直してください: {old:?}"
    );
}

#[test]
#[ignore = "assets の画像を書き換える"]
fn write_the_pictures() {
    fs::create_dir_all(Path::new(ASSETS).join("store")).unwrap();
    for (name, bytes) in files() {
        fs::write(Path::new(ASSETS).join(name), bytes).unwrap();
    }
}
