//! 動く値の、途中の値。

use std::{fmt::Write as _, str::FromStr as _};

use resvg::tiny_skia::Transform;
use svgtypes::{Color, PathParser, PathSegment, SimplePathSegment, SimplifyingPathParser};

/// `a` から `b` へ、`share` だけ進んだ値。混ぜられなければ、途中で切り替える。
pub fn mix(a: &str, b: &str, share: f64) -> String {
    let nearer = if share < 0.5 { a } else { b };
    if a == b {
        return a.to_owned();
    }
    if let (Ok(a), Ok(b)) = (Color::from_str(a.trim()), Color::from_str(b.trim())) {
        let side = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * share) as f32;
        let [red, green, blue, alpha] = [
            side(a.red, b.red),
            side(a.green, b.green),
            side(a.blue, b.blue),
            side(a.alpha, b.alpha),
        ]
        .map(|side| side.round().clamp(0., 255.) as u8);
        return format!("rgba({red},{green},{blue},{:.3})", f32::from(alpha) / 255.);
    }
    zip(a, b, |a, b| a + (b - a) * share).unwrap_or_else(|| nearer.to_owned())
}

/// 数ごとに足したもの。形が違えば `None`。
pub fn add(a: &str, b: &str) -> Option<String> {
    zip(a, b, |a, b| a + b)
}

fn zip(a: &str, b: &str, of: impl Fn(f64, f64) -> f64) -> Option<String> {
    let (mut a, mut b) = (pieces(a), pieces(b));
    // 0 は、単位を省ける。
    for (short, long) in [(true, false), (false, true)] {
        let (short, long) = match (short, long) {
            (true, _) => (&mut a, &b),
            _ => (&mut b, &a),
        };
        if let ([Piece::Number(_)], [Piece::Number(_), Piece::Word(unit)]) =
            (short.as_slice(), long.as_slice())
        {
            short.push(Piece::Word(unit));
        }
    }
    if a.len() != b.len() {
        return None;
    }
    let mut text = String::new();
    let mut was_number = false;
    for pair in a.iter().zip(&b) {
        match pair {
            (Piece::Number(a), Piece::Number(b)) => {
                let space = if was_number { " " } else { "" };
                write!(text, "{space}{}", short(of(*a, *b))).ok()?;
                was_number = true;
            }
            (Piece::Word(a), Piece::Word(b)) if a == b => {
                text.push_str(a);
                was_number = false;
            }
            _ => return None,
        }
    }
    Some(text)
}

/// 書いたときに長くなりすぎない数。
fn short(number: f64) -> f64 {
    (number * 1e4).round() / 1e4
}

#[derive(Debug, PartialEq)]
enum Piece<'a> {
    Number(f64),
    Word(&'a str),
}

/// 数と、そのほかに分けたもの。数の間の空白とコンマは、省く。
fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let is_after_number = matches!(pieces.last(), Some(Piece::Number(_)));
        if is_after_number {
            let next = rest.trim_start_matches([' ', ',', '\n', '\t', '\r']);
            if number(next).is_some() {
                rest = next;
            }
        }
        if let Some((value, length)) = number(rest) {
            pieces.push(Piece::Number(value));
            rest = &rest[length..];
            continue;
        }
        let mut length = 0;
        for (index, c) in rest.char_indices() {
            if index > 0 && number(&rest[index..]).is_some() {
                break;
            }
            length = index + c.len_utf8();
        }
        pieces.push(Piece::Word(&rest[..length]));
        rest = &rest[length..];
    }
    pieces
}

/// 先頭の数と、その長さ。
fn number(text: &str) -> Option<(f64, usize)> {
    let bytes = text.as_bytes();
    let digits = |mut at: usize| {
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        at
    };
    let start = usize::from(matches!(bytes.first(), Some(b'-' | b'+')));
    let whole = digits(start);
    let mut end = whole;
    if bytes.get(whole) == Some(&b'.') {
        let part = digits(whole + 1);
        if part > whole + 1 {
            end = part;
        }
    }
    if end == start {
        return None;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let sign = end + 1 + usize::from(matches!(bytes.get(end + 1), Some(b'-' | b'+')));
        let power = digits(sign);
        if power > sign {
            end = power;
        }
    }
    Some((text[..end].parse().ok()?, end))
}

/// 混ぜられるように、命令ごとに区切って書き直したパス。
pub fn path(text: &str) -> String {
    let text = text.trim();
    let inside = text
        .strip_prefix("path(")
        .and_then(|rest| rest.strip_suffix(')'));
    let text = inside.map_or(text, |inside| inside.trim().trim_matches(['"', '\'']));
    let mut path = String::new();
    for segment in PathParser::from(text) {
        let Ok(segment) = segment else { break };
        let (name, abs, numbers) = match segment {
            PathSegment::MoveTo { abs, x, y } => ('M', abs, vec![x, y]),
            PathSegment::LineTo { abs, x, y } => ('L', abs, vec![x, y]),
            PathSegment::HorizontalLineTo { abs, x } => ('H', abs, vec![x]),
            PathSegment::VerticalLineTo { abs, y } => ('V', abs, vec![y]),
            PathSegment::CurveTo {
                abs,
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => ('C', abs, vec![x1, y1, x2, y2, x, y]),
            PathSegment::SmoothCurveTo { abs, x2, y2, x, y } => ('S', abs, vec![x2, y2, x, y]),
            PathSegment::Quadratic { abs, x1, y1, x, y } => ('Q', abs, vec![x1, y1, x, y]),
            PathSegment::SmoothQuadratic { abs, x, y } => ('T', abs, vec![x, y]),
            PathSegment::EllipticalArc {
                abs,
                rx,
                ry,
                x_axis_rotation,
                large_arc,
                sweep,
                x,
                y,
            } => {
                let flags = [large_arc, sweep].map(|flag| f64::from(u8::from(flag)));
                (
                    'A',
                    abs,
                    vec![rx, ry, x_axis_rotation, flags[0], flags[1], x, y],
                )
            }
            PathSegment::ClosePath { abs } => ('Z', abs, Vec::new()),
        };
        path.push(if abs { name } else { name.to_ascii_lowercase() });
        for (index, number) in numbers.iter().enumerate() {
            let space = if index > 0 { " " } else { "" };
            let _ = write!(path, "{space}{number}");
        }
    }
    path
}

/// 点の並び。`animateMotion` の通り道に使う。
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    points: Vec<[f64; 2]>,
    /// 最初の点からの道のり。
    lengths: Vec<f64>,
}

impl Route {
    /// 曲がった所を分ける数。
    const PARTS: u32 = 24;
    /// 点の数の上限。
    const POINTS: usize = 100_000;

    pub fn size(&self) -> usize {
        size_of_val(&*self.points) + size_of_val(&*self.lengths)
    }

    pub fn parse(path: &str) -> Option<Self> {
        let mut points: Vec<[f64; 2]> = Vec::new();
        let mut start = [0.; 2];
        for segment in SimplifyingPathParser::from(path) {
            if points.len() > Self::POINTS {
                return None;
            }
            let last = points.last().copied().unwrap_or_default();
            match segment.ok()? {
                SimplePathSegment::MoveTo { x, y } => {
                    start = [x, y];
                    points.push(start);
                }
                SimplePathSegment::LineTo { x, y } => points.push([x, y]),
                SimplePathSegment::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => points.extend(bend([last, [x1, y1], [x2, y2], [x, y]])),
                SimplePathSegment::Quadratic { x1, y1, x, y } => {
                    let toward = |from: [f64; 2]| {
                        [
                            from[0] + (x1 - from[0]) * 2. / 3.,
                            from[1] + (y1 - from[1]) * 2. / 3.,
                        ]
                    };
                    points.extend(bend([last, toward(last), toward([x, y]), [x, y]]));
                }
                SimplePathSegment::ClosePath => points.push(start),
            }
        }
        let mut length = 0.;
        let steps = points.windows(2).map(|pair| {
            length += f64::hypot(pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]);
            length
        });
        let lengths: Vec<_> = [0.].into_iter().chain(steps).collect();
        (!points.is_empty()).then_some(Self { points, lengths })
    }

    /// `share` だけ進んだ所と、進む向き。向きは度。
    pub fn at(&self, share: f64) -> ([f64; 2], f64) {
        let whole = self.lengths.last().copied().unwrap_or_default();
        let length = whole * share.clamp(0., 1.);
        let next = self.lengths.partition_point(|&at| at < length);
        let next = next.clamp(1, self.points.len().max(2) - 1);
        let (Some(from), Some(to)) = (self.points.get(next - 1), self.points.get(next)) else {
            return (self.points[0], 0.);
        };
        let step = self.lengths[next] - self.lengths[next - 1];
        let share = match step > 0. {
            true => (length - self.lengths[next - 1]) / step,
            false => 0.,
        };
        let [x, y] = [0, 1].map(|side| to[side] - from[side]);
        let at = [from[0] + x * share, from[1] + y * share];
        (at, y.atan2(x).to_degrees())
    }
}

fn bend(points: [[f64; 2]; 4]) -> impl Iterator<Item = [f64; 2]> {
    (1..=Route::PARTS).map(move |part| {
        let t = f64::from(part) / f64::from(Route::PARTS);
        let u = 1. - t;
        let shares = [u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t];
        [0, 1].map(|side| {
            (0..4)
                .map(|index| points[index][side] * shares[index])
                .sum()
        })
    })
}

/// CSS の `transform` の、1つの関数。長さは px、角度は度。
#[derive(Debug, Clone, PartialEq)]
pub struct Act {
    name: &'static str,
    values: Vec<f64>,
}

/// CSS の `transform`。読めなければ `None`。`none` は、空。
///
/// `area` は、`%` の元になる幅と高さ。
pub fn acts(text: &str, area: [f64; 2]) -> Option<Vec<Act>> {
    let mut acts = Vec::new();
    let mut rest = text.trim();
    if rest == "none" {
        return Some(acts);
    }
    while !rest.is_empty() {
        let (name, inside) = rest.split_once('(')?;
        let (inside, after) = inside.split_once(')')?;
        rest = after.trim_start_matches([' ', ',', '\n', '\t', '\r']);
        let values = inside.split([',', ' ', '\n', '\t']);
        let values: Vec<_> = values.filter(|value| !value.is_empty()).collect();
        let length = |index: usize, side: usize| {
            values
                .get(index)
                .map_or(Some(0.), |value| length(value, area[side]))
        };
        let plain = |index: usize| values.get(index)?.parse::<f64>().ok();
        let turn = |index: usize| values.get(index).map_or(Some(0.), |value| degrees(value));
        let (name, values) = match name.trim() {
            "translate" | "translate3d" => ("translate", vec![length(0, 0)?, length(1, 1)?]),
            "translateX" => ("translate", vec![length(0, 0)?, 0.]),
            "translateY" => ("translate", vec![0., length(0, 1)?]),
            "scale" | "scale3d" => ("scale", vec![plain(0)?, plain(1).or(plain(0))?]),
            "scaleX" => ("scale", vec![plain(0)?, 1.]),
            "scaleY" => ("scale", vec![1., plain(0)?]),
            "rotate" | "rotateZ" => ("rotate", vec![turn(0)?]),
            // 奥行きは描けないので、正面から見た幅だけを変える。
            "rotateX" => ("turn", vec![turn(0)?, 0.]),
            "rotateY" => ("turn", vec![0., turn(0)?]),
            "skew" => ("skew", vec![turn(0)?, turn(1)?]),
            "skewX" => ("skew", vec![turn(0)?, 0.]),
            "skewY" => ("skew", vec![0., turn(0)?]),
            "matrix" => ("matrix", (0..6).map(plain).collect::<Option<_>>()?),
            "translateZ" | "scaleZ" | "perspective" => continue,
            _ => return None,
        };
        acts.push(Act { name, values });
    }
    Some(acts)
}

impl Act {
    /// 何も動かさない、同じ関数。
    fn still(&self) -> Self {
        let values = match self.name {
            "scale" => vec![1., 1.],
            "matrix" => vec![1., 0., 0., 1., 0., 0.],
            _ => vec![0.; self.values.len()],
        };
        Self { values, ..*self }
    }

    fn matrix(&self) -> Transform {
        let value = |index: usize| self.values[index] as f32;
        let tan = |index: usize| value(index).to_radians().tan();
        let cos = |index: usize| value(index).to_radians().cos();
        match self.name {
            "translate" => Transform::from_translate(value(0), value(1)),
            "scale" => Transform::from_scale(value(0), value(1)),
            "rotate" => Transform::from_rotate(value(0)),
            "turn" => Transform::from_scale(cos(1), cos(0)),
            "skew" => Transform::from_skew(tan(0), tan(1)),
            _ => Transform::from_row(value(0), value(1), value(2), value(3), value(4), value(5)),
        }
    }
}

/// `a` から `b` へ、`share` だけ進んだ動き。
pub fn mix_acts(a: &[Act], b: &[Act], share: f64) -> Transform {
    let still = |acts: &[Act]| acts.iter().map(Act::still).collect::<Vec<_>>();
    let (a, b) = match (a.is_empty(), b.is_empty()) {
        (true, false) => (still(b), b.to_vec()),
        (false, true) => (a.to_vec(), still(a)),
        _ => (a.to_vec(), b.to_vec()),
    };
    let is_same = a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| a.name == b.name);
    if !is_same {
        let [a, b] = [a, b].map(|acts| whole(&acts));
        let side = |a: f32, b: f32| a + (b - a) * share as f32;
        return Transform::from_row(
            side(a.sx, b.sx),
            side(a.ky, b.ky),
            side(a.kx, b.kx),
            side(a.sy, b.sy),
            side(a.tx, b.tx),
            side(a.ty, b.ty),
        );
    }
    let mixed = a.iter().zip(&b).map(|(a, b)| Act {
        name: a.name,
        values: (a.values.iter().zip(&b.values))
            .map(|(a, b)| a + (b - a) * share)
            .collect(),
    });
    whole(&mixed.collect::<Vec<_>>())
}

fn whole(acts: &[Act]) -> Transform {
    let acts = acts.iter().map(Act::matrix);
    acts.fold(Transform::identity(), |whole, act| whole.pre_concat(act))
}

/// `12px` か `50%` のような長さ。`whole` は、`%` の元。
pub fn length(text: &str, whole: f64) -> Option<f64> {
    let (value, end) = number(text)?;
    Some(match &text[end..] {
        "" | "px" => value,
        "%" => whole * value / 100.,
        "em" | "rem" => value * 16.,
        _ => return None,
    })
}

fn degrees(text: &str) -> Option<f64> {
    let (value, end) = number(text)?;
    Some(match &text[end..] {
        "" | "deg" => value,
        "turn" => value * 360.,
        "rad" => value.to_degrees(),
        "grad" => value * 0.9,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_mixed_inside_any_text() {
        for (a, b, mixed) in [
            ("0", "10", "2.5"),
            ("0", "8px", "2px"),
            ("1 2,3", "5,2 3", "2 2 3"),
            ("M0 0L-4 8", "M4 0L0 0", "M1 0L-3 6"),
            ("0%", "100%", "25%"),
            ("none", "10", "none"),
            ("#000000", "#ff0000", "rgba(64,0,0,1.000)"),
        ] {
            assert_eq!(mix(a, b, 0.25), mixed, "{a} と {b}");
        }
        assert_eq!(add("1 2", "3 4").as_deref(), Some("4 6"));
    }

    #[test]
    fn flags_of_an_arc_are_kept_apart() {
        assert_eq!(path("m1 2a5 5 0 0110-3z"), "m1 2a5 5 0 0 1 10 -3z");
        assert_eq!(path("path('M0,0 H5')"), "M0 0H5");
    }

    #[test]
    fn route_is_followed_at_a_steady_speed() {
        let route = Route::parse("M0 0H10V30").unwrap();
        assert_eq!(route.at(0.), ([0., 0.], 0.));
        assert_eq!(route.at(0.5), ([10., 10.], 90.));
        assert_eq!(route.at(1.), ([10., 30.], 90.));
        assert_eq!(Route::parse("M3 4").unwrap().at(0.5), ([3., 4.], 0.));
    }

    #[test]
    fn transforms_are_mixed_by_their_functions() {
        let acts = |text| acts(text, [200., 100.]).unwrap();
        let mixed = |a, b, share| mix_acts(&acts(a), &acts(b), share);
        let [half, turned] = [
            mixed("none", "rotate(360deg)", 0.5),
            mixed("rotate(0)", "rotate(.5turn)", 1.),
        ];
        // 行列を混ぜると、半回転で潰れてしまう。
        assert!((half.sx + 1.).abs() < 1e-3 && (turned.sx + 1.).abs() < 1e-3);
        let moved = mixed("translate(0, 0)", "translate(50%, 50%)", 0.5);
        assert_eq!((moved.tx, moved.ty), (50., 25.));
        assert_eq!(super::acts("spin(1)", [0.; 2]), None);
    }
}
