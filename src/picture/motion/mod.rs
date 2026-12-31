//! 動く SVG を、決めた時刻の、止まった SVG に書き直す。
//!
//! 絵にする resvg は動きを扱わないので、動く値だけを計算して、元の文字の間にはさむ。扱うのは、SMIL（`animate` など）と、
//! CSS の `@keyframes`。JavaScript と、画面の操作で始まる動きは扱わない。

mod css;
mod reader;
mod timing;
mod value;

use std::fmt::Write as _;

use resvg::{
    tiny_skia::Transform,
    usvg::roxmltree::{Document, ParsingOptions},
};

use reader::Reader;
use timing::{Clock, Ease};
use value::{Act, Route};

/// 動く値の数の上限。
const TRACKS: usize = 2000;

/// 動く値の、合わせた大きさの上限。バイト。
///
/// 1つの長い指定を多くの要素に当てると、要素の数だけ写すので、小さな SVG でもメモリを使い切る。
const ROOM: usize = 16 * 1024 * 1024;

/// 属性ではなく、`style` に書くもの。ほかの指定より優先される。
const STYLED: [&str; 27] = [
    "clip-path",
    "color",
    "display",
    "fill",
    "fill-opacity",
    "fill-rule",
    "filter",
    "flood-color",
    "flood-opacity",
    "font-size",
    "letter-spacing",
    "lighting-color",
    "mask",
    "mix-blend-mode",
    "opacity",
    "stop-color",
    "stop-opacity",
    "stroke",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-opacity",
    "stroke-width",
    "visibility",
    "word-spacing",
];

/// `style` に書けないが、CSS で動かせるもの。
const SHAPED: [&str; 10] = [
    "cx", "cy", "d", "height", "r", "rx", "ry", "width", "x", "y",
];

/// 動く SVG。
pub struct Motion {
    /// 止まったままの文字と、その後ろに入る、動く要素の番号。
    pieces: Vec<(String, Option<usize>)>,
    targets: Vec<Target>,
    /// これより先は、もう変わらない時刻。秒。
    pub end: f64,
}

/// 動く要素。
#[derive(Default)]
struct Target {
    /// 元の `style`。
    style: String,
    /// 動かす属性の、元の値。効いていない間は、これに戻す。
    plain: Vec<(String, String)>,
    /// 元の `transform`。
    still: Transform,
    /// `transform-origin` の位置。
    origin: [f64; 2],
    /// 位置を、要素の大きさから決めるときの、割合と長さ。測るまでの間だけ持つ。
    origin_in_box: Option<[[f64; 2]; 2]>,
    /// 元の `id`。なければ、付けた名前。
    id: String,
    has_id: bool,
    /// `transform` を書き直すか。
    moves: bool,
    tracks: Vec<Track>,
}

/// 1つの値の動き。
struct Track {
    name: String,
    clock: Clock,
    /// 値のある時点。早い順。
    times: Vec<f64>,
    /// 時点の間の速さ。
    eases: Vec<Ease>,
    values: Values,
    /// 途中の値を作らず、切り替えるか。
    is_discrete: bool,
    /// 元の値に足すか。
    is_added: bool,
}

enum Values {
    Text(Vec<String>),
    /// CSS の `transform`。元の文字は、要素を測ったあとで、`%` を数にし直すために残す。
    Acts(Vec<String>, Vec<Vec<Act>>),
    /// `animateTransform`。書き方は、SVG の `transform`。
    Turns(Vec<String>),
    /// 通り道、時点ごとの進んだ割合、向き。
    Route(Route, Vec<f64>, Facing),
}

impl Values {
    /// およその大きさ。バイト。
    fn size(&self) -> usize {
        match self {
            Self::Text(texts) | Self::Acts(texts, _) | Self::Turns(texts) => texts
                .iter()
                .map(|text| text.len() + size_of::<String>())
                .sum(),
            Self::Route(route, ..) => route.size(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Facing {
    Still(f64),
    /// 進む向きに、この角度を足す。
    Ahead(f64),
}

impl Motion {
    /// `svg` の動き。動くものがないか、読めなければ `None`。
    ///
    /// `measure` は、止まった SVG と要素の名前から、その要素の位置と大きさを返す。
    pub fn parse(
        svg: &str,
        measure: impl Fn(&str, &[&str]) -> Vec<Option<[f64; 4]>>,
    ) -> Option<Self> {
        // 読むのに時間がかかるので、動くものがなさそうなら、調べない。
        if !["<animate", "<set", "keyframes"]
            .iter()
            .any(|word| svg.contains(word))
        {
            return None;
        }
        let options = ParsingOptions {
            allow_dtd: true,
            ..ParsingOptions::default()
        };
        let document = Document::parse_with_options(svg, options).ok()?;
        let mut reader = Reader::new(&document);
        reader.read_css();
        reader.read_smil();
        let mut motion = reader.finish(svg)?;
        let boxed = motion.targets.iter().enumerate();
        let boxed = boxed.filter(|(_, target)| target.origin_in_box.is_some());
        let boxed: Vec<_> = boxed.map(|(index, _)| index).collect();
        if !boxed.is_empty() {
            let ids: Vec<_> = boxed
                .iter()
                .map(|&index| motion.targets[index].id.as_str())
                .collect();
            let boxes = measure(&motion.write(None), &ids);
            for (index, bounds) in boxed.into_iter().zip(boxes) {
                motion.targets[index].settle(bounds.unwrap_or_default());
            }
        }
        Some(motion)
    }

    /// `time` 秒の、止まった SVG。`None` なら、動かす前の位置に置いたもの。
    pub fn write(&self, time: Option<f64>) -> String {
        let mut svg = String::new();
        for (text, target) in &self.pieces {
            svg.push_str(text);
            if let Some(target) = target {
                self.targets[*target].write(time, &mut svg);
            }
        }
        svg
    }
}

impl Target {
    /// 要素の位置と大きさがわかったので、回す中心を決める。
    fn settle(&mut self, [x, y, width, height]: [f64; 4]) {
        if let Some([across, down]) = self.origin_in_box.take() {
            self.origin = [
                x + width * across[0] + across[1],
                y + height * down[0] + down[1],
            ];
            for track in &mut self.tracks {
                if let Values::Acts(texts, acts) = &mut track.values {
                    *acts = read_acts(texts, [width, height]);
                }
            }
        }
    }

    fn write(&self, time: Option<f64>, svg: &mut String) {
        // 先頭や途中に `;` だけがあると、その先は読まれない。
        let mut styles = self.style.trim().trim_end_matches(';').to_owned();
        if !styles.is_empty() {
            styles.push(';');
        }
        let mut attributes = self.plain.clone();
        let mut transform = None;
        let mut route = Transform::identity();
        for track in &self.tracks {
            let Some(share) = time.and_then(|time| track.clock.at(time)) else {
                continue;
            };
            let (from, to, share) = track.place(share);
            match &track.values {
                Values::Text(values) => {
                    let value = value::mix(&values[from], &values[to], share);
                    match STYLED.contains(&track.name.as_str()) {
                        true => _ = write!(styles, "{}:{value} !important;", track.name),
                        false => {
                            attributes.retain(|(name, _)| *name != track.name);
                            attributes.push((track.name.clone(), value));
                        }
                    }
                }
                Values::Acts(_, values) => {
                    let [x, y] = self.origin.map(|side| side as f32);
                    let moved = value::mix_acts(&values[from], &values[to], share);
                    let moved = Transform::from_translate(x, y)
                        .pre_concat(moved)
                        .pre_translate(-x, -y);
                    transform = Some(moved);
                }
                Values::Turns(values) => {
                    let value = value::mix(&values[from], &values[to], share);
                    let moved = matrix(&value).unwrap_or_default();
                    let under = transform.unwrap_or(self.still);
                    transform = Some(match track.is_added {
                        true => under.pre_concat(moved),
                        false => moved,
                    });
                }
                Values::Route(path, places, facing) => {
                    let place = places[from] + (places[to] - places[from]) * share;
                    let ([x, y], ahead) = path.at(place);
                    let angle = match facing {
                        Facing::Still(angle) => *angle,
                        Facing::Ahead(angle) => ahead + angle,
                    };
                    route = Transform::from_translate(x as f32, y as f32).pre_rotate(angle as f32);
                }
            }
        }
        // 測るときは、要素の中の位置だけが要る。
        let transform = match time {
            Some(_) => route.pre_concat(transform.unwrap_or(self.still)),
            None => Transform::identity(),
        };
        if self.moves {
            let Transform {
                sx,
                ky,
                kx,
                sy,
                tx,
                ty,
            } = transform;
            let _ = write!(
                styles,
                "transform-origin:0 0 !important;transform:matrix({sx} {ky} {kx} {sy} {tx} {ty}) !important;"
            );
        }
        if !self.has_id {
            let _ = write!(svg, " id=\"{}\"", self.id);
        }
        let _ = write!(svg, " style=\"{}\"", escaped(&styles));
        for (name, value) in attributes {
            let _ = write!(svg, " {name}=\"{}\"", escaped(&value));
        }
    }
}

impl Track {
    /// `share` だけ進んだときの、前と後ろの時点の番号と、その間の割合。
    fn place(&self, share: f64) -> (usize, usize, f64) {
        let next = self.times.partition_point(|&time| time <= share);
        let from = next.saturating_sub(1);
        if self.is_discrete || next >= self.times.len() || next == 0 {
            return (from, from, 0.);
        }
        let local = (share - self.times[from]) / (self.times[next] - self.times[from]);
        let ease = self.eases.get(from).copied().unwrap_or(Ease::Linear);
        (from, next, ease.at(local))
    }
}

/// 読めない動きは、動かさないものにする。
fn read_acts(texts: &[String], area: [f64; 2]) -> Vec<Vec<Act>> {
    let texts = texts.iter();
    texts
        .map(|text| value::acts(text, area).unwrap_or_default())
        .collect()
}

/// 書いてある順の `transform` の行列。
fn matrix(text: &str) -> Option<Transform> {
    let read: svgtypes::Transform = text.parse().ok()?;
    let [a, b, c, d, e, f] =
        [read.a, read.b, read.c, read.d, read.e, read.f].map(|side| side as f32);
    Some(Transform::from_row(a, b, c, d, e, f))
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 全部の要素が、左上 (10, 20)、幅 40、高さ 60 だとして読む。
    fn motion(inside: &str) -> Option<Motion> {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 100 100">{inside}</svg>"#
        );
        Motion::parse(&svg, |still, ids| {
            assert!(Document::parse(still).is_ok(), "{still}");
            ids.iter().map(|_| Some([10., 20., 40., 60.])).collect()
        })
    }

    /// `time` 秒の、`id` が `a` の要素の、`name` の値。
    fn value(inside: &str, time: f64, name: &str) -> String {
        let svg = motion(inside).unwrap().write(Some(time));
        let document = Document::parse(&svg).unwrap_or_else(|error| panic!("{error}: {svg}"));
        let mut nodes = document.descendants();
        let node = nodes
            .find(|node| node.attribute("id") == Some("a"))
            .unwrap();
        let style = node.attribute("style").unwrap_or_default();
        let styled = simplecss::DeclarationTokenizer::from(style);
        let styled = styled.filter(|said| said.name == name).last();
        styled
            .map_or_else(
                || node.attribute(name).unwrap_or_default(),
                |said| said.value,
            )
            .to_owned()
    }

    #[test]
    fn still_svg_has_no_motion() {
        assert!(motion("<rect/>").is_none());
        // 押すと始まるものは、始まらない。
        assert!(
            motion(r#"<rect><animate attributeName="x" begin="click" dur="1s" to="5"/></rect>"#)
                .is_none()
        );
        assert!(motion("<style>@keyframes a{to{x:1}}</style><rect/>").is_none());
    }

    #[test]
    fn attributes_move_and_come_back() {
        let once = r#"<rect id="a" x="3" style="fill:red"><animate attributeName="x" begin="1s" dur="2s" values="0;10"/></rect>"#;
        for (time, x) in [(0.5, "3"), (1., "0"), (2., "5"), (4., "3")] {
            assert_eq!(value(once, time, "x"), x, "{time} 秒");
        }
        assert_eq!(value(once, 2., "fill"), "red");
        assert_eq!(motion(once).unwrap().end, 3.);
        let kept = once.replace("begin", r#"fill="freeze" begin"#);
        assert_eq!(value(&kept, 9., "x"), "10");
        // ほかの要素を、名前で指すもの。
        let linked = r##"<rect id="a"/><set xlink:href="#a" attributeName="fill" to="blue"/>"##;
        assert_eq!(value(linked, 0., "fill"), "blue");
    }

    #[test]
    fn turns_are_added_to_the_place_when_asked() {
        let turn = r#"<g id="a" transform="translate(5 0)"><animateTransform attributeName="transform" type="translate" dur="1s" repeatCount="indefinite" values="0;10 20" additive="sum"/></g>"#;
        assert_eq!(value(turn, 0.5, "transform"), "matrix(1 0 0 1 10 10)");
        let replaced = turn.replace("sum", "replace");
        assert_eq!(value(&replaced, 0.5, "transform"), "matrix(1 0 0 1 5 10)");
        let along =
            r#"<g id="a"><animateMotion dur="2s" path="M0 0H20" repeatCount="indefinite"/></g>"#;
        assert_eq!(value(along, 1., "transform"), "matrix(1 0 0 1 10 0)");
    }

    #[test]
    fn keyframes_move_around_the_chosen_center() {
        let scaled = |more: &str| {
            format!(
                "<style>@keyframes p{{50%{{transform:scale(3);opacity:0}}}}\
                 #a{{animation:p 2s linear infinite;{more}}}</style><rect id=\"a\"/>"
            )
        };
        let transform = |more: &str| value(&scaled(more), 1., "transform");
        assert_eq!(transform(""), "matrix(3 0 0 3 0 0)");
        assert_eq!(
            transform("transform-origin:center"),
            "matrix(3 0 0 3 -100 -100)"
        );
        // 要素の真ん中は (30, 50)。
        assert_eq!(
            transform("transform-origin:center;transform-box:fill-box"),
            "matrix(3 0 0 3 -60 -100)"
        );
        // 書いていない始めと終わりは、元の値。
        assert_eq!(value(&scaled(""), 0.5, "opacity"), "0.5");
    }

    #[test]
    fn strange_numbers_do_not_break() {
        for inside in [
            r#"<g><animate attributeName="x" dur="0s" values="1;2"/></g>"#,
            r#"<g><animate attributeName="x" dur="1e-300s" values=";" repeatCount="indefinite"/></g>"#,
            r#"<g><animate attributeName="x" dur="1s" values="1;2;3" keyTimes="0;1"/></g>"#,
            r#"<g><animateMotion dur="1s" path="M5 5"/></g>"#,
            r#"<g><animateMotion dur="1s"/></g>"#,
            r#"<g><animateTransform type="rotate" dur="1s" values="a;b"/></g>"#,
            "<style>@keyframes a{to{transform:x(}}g{animation:a 1e-300s infinite}</style><g/>",
            "<style>@keyframes a{to{opacity:}}g{animation:a 1s steps(0) 9e99}</style><g/>",
        ] {
            let Some(motion) = motion(inside) else {
                continue;
            };
            for time in [0., 0.5, 1., 1e9] {
                let svg = motion.write(Some(time));
                assert!(Document::parse(&svg).is_ok(), "{svg}");
            }
        }
    }

    /// 1つの長い指定を、多くの要素に当てたもの。
    #[test]
    fn motion_that_would_fill_the_memory_stays_still() {
        let path = "M0 0".to_owned() + &"L1 1".repeat(100_000);
        let sheet = format!("@keyframes a{{from{{d:path('{path}')}}}}path{{animation:a 1s}}");
        let sheet = |count| {
            format!(
                "<style>{sheet}</style>{}",
                r#"<path d="M0 0"/>"#.repeat(count)
            )
        };
        assert!(motion(&sheet(2)).is_some());
        assert!(motion(&sheet(100)).is_none());
        let moving = format!(
            "<animateMotion path=\"{}\" dur=\"1s\"/>",
            "M0 0L9 9".repeat(4_000)
        );
        let moving = |count| format!("<g>{}</g>", moving.repeat(count));
        assert!(motion(&moving(2)).is_some());
        assert!(motion(&moving(200)).is_none());
    }
}
