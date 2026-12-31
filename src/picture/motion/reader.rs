//! SVG から、動く要素と、その動きを集める。

use std::{collections::HashMap, ops::Range};

use resvg::{
    tiny_skia::Transform,
    usvg::roxmltree::{Document, Node, NodeId},
};
use simplecss::{DeclarationTokenizer, StyleSheet};

use super::{
    Facing, Motion, ROOM, SHAPED, STYLED, TRACKS, Target, Track, Values,
    css::{self, Found, Sheet},
    matrix, read_acts,
    timing::{Begin, Clock, Ease, HORIZON, Plan, Spans, clock_value, four, spans},
    value::{self, Route},
};

pub struct Reader<'a, 'input> {
    document: &'a Document<'input>,
    sheet: Sheet,
    /// 図の全体の、幅と高さ。
    area: [f64; 2],
    targets: Vec<Target>,
    /// `targets` と同じ順。
    nodes: Vec<NodeId>,
    places: HashMap<NodeId, usize>,
    /// 動く値に使ってよい、残りの大きさ。バイト。足りなくなったら `None`。
    room: Option<usize>,
}

/// 要素への指定。あとのものほど、優先される。
type Said = Vec<(String, String)>;

impl<'a, 'input> Reader<'a, 'input> {
    pub fn new(document: &'a Document<'input>) -> Self {
        let mut sheet = Sheet::default();
        for node in elements(document).filter(|node| node.has_tag_name_of("style")) {
            let texts = node.children().filter_map(|child| child.text());
            sheet.parse(&texts.collect::<String>());
        }
        let root = document.root_element();
        let view = root.attribute("viewBox").and_then(|view| {
            let sides = view.split([' ', ',']).filter(|side| !side.is_empty());
            let sides: Option<Vec<f64>> = sides.map(|side| side.parse().ok()).collect();
            let &[_, _, width, height] = sides?.as_slice() else {
                return None;
            };
            Some([width, height])
        });
        let side = |name| value::length(root.attribute(name)?, 0.);
        let own = || Some([side("width")?, side("height")?]);
        Self {
            document,
            sheet,
            area: view.or_else(own).unwrap_or([100.; 2]),
            targets: Vec::new(),
            nodes: Vec::new(),
            places: HashMap::new(),
            room: Some(ROOM),
        }
    }

    pub fn read_css(&mut self) {
        if self.sheet.keys.is_empty() {
            return;
        }
        let plain = std::mem::take(&mut self.sheet.plain);
        let sheet = StyleSheet::parse(&plain);
        for node in elements(self.document) {
            let said = said(node, &sheet);
            for animation in css::animations(&said) {
                self.add_css(node, &said, &animation);
                if self.room.is_none() {
                    return;
                }
            }
        }
        self.sheet.plain = plain;
    }

    fn add_css(&mut self, node: Node<'a, 'input>, said: &Said, animation: &css::Animation) {
        let Some(keys) = self.sheet.keys.get(&animation.name) else {
            return;
        };
        let mut names: Vec<&str> = Vec::new();
        for (name, _) in keys.iter().flat_map(|key| &*key.values) {
            let is_known = name == "transform"
                || STYLED.contains(&name.as_str())
                || SHAPED.contains(&name.as_str());
            if is_known && !names.contains(&name.as_str()) {
                names.push(name);
            }
        }
        let mut tracks = Vec::new();
        for name in names {
            let base = base(node, said, name);
            let mut times = Vec::new();
            let mut values: Vec<String> = Vec::new();
            let mut eases = Vec::new();
            for key in keys {
                let mut own = key.values.iter().rev();
                let Some((_, value)) = own.find(|(own, _)| own == name) else {
                    continue;
                };
                let ease = key.ease.unwrap_or(animation.ease);
                if times.last() == Some(&key.share) {
                    // 同じ時点なら、あとに書いたもの。
                    values.pop();
                    times.pop();
                    eases.pop();
                }
                self.room = spend(self.room, value.len() + size_of::<Track>());
                if self.room.is_none() {
                    return;
                }
                times.push(key.share);
                values.push(value.clone());
                eases.push(ease);
            }
            // 始めと終わりを書かなければ、元の値から始めて、元の値に戻る。
            if times[0] > 0. {
                times.insert(0, 0.);
                values.insert(0, base.clone().unwrap_or_else(|| values[0].clone()));
                eases.insert(0, animation.ease);
            }
            if times[times.len() - 1] < 1. {
                times.push(1.);
                values.push(base.unwrap_or_else(|| values[values.len() - 1].clone()));
                eases.push(animation.ease);
            }
            let values = match name {
                "transform" => {
                    let acts = read_acts(&values, self.area);
                    Values::Acts(values, acts)
                }
                "d" => Values::Text(values.iter().map(|path| value::path(path)).collect()),
                name if SHAPED.contains(&name) => {
                    let bare = |value: &String| match value.strip_suffix("px") {
                        Some(value) => value.to_owned(),
                        None => value.clone(),
                    };
                    Values::Text(values.iter().map(bare).collect())
                }
                _ => Values::Text(values),
            };
            tracks.push(Track {
                name: name.to_owned(),
                clock: Clock::Cycle(animation.cycle.clone()),
                times,
                eases,
                values,
                is_discrete: false,
                is_added: false,
            });
        }
        if tracks.is_empty() {
            return;
        }
        let area = self.area;
        let target = self.target(node, said);
        if tracks.iter().any(|track| track.name == "transform") {
            let find = |name| said.iter().rev().find(|(own, _)| own == name);
            let find = |name| find(name).map(|(_, value)| value.as_str());
            let origin = origin(find("transform-origin").unwrap_or("0 0"));
            match find("transform-box") {
                Some("fill-box" | "content-box" | "border-box") => {
                    target.origin_in_box = Some(origin);
                }
                _ => {
                    target.origin =
                        [0, 1].map(|side| area[side] * origin[side][0] + origin[side][1]);
                }
            }
        }
        target.tracks.extend(tracks);
    }

    /// `node` の控え。なければ作る。
    fn target(&mut self, node: Node<'a, 'input>, said: &Said) -> &mut Target {
        let area = self.area;
        let index = *self.places.entry(node.id()).or_insert_with(|| {
            let own = node.attribute("transform").and_then(matrix);
            let mut by_css = said.iter().rev().filter(|(name, _)| name == "transform");
            let by_css = by_css.next().and_then(|(_, text)| value::acts(text, area));
            let by_css = by_css.map(|acts| value::mix_acts(&acts, &acts, 0.));
            let index = self.targets.len();
            self.targets.push(Target {
                style: node.attribute("style").unwrap_or_default().to_owned(),
                still: by_css.or(own).unwrap_or(Transform::identity()),
                id: match node.attribute("id") {
                    Some(id) => id.to_owned(),
                    None => format!("skimado-{index}"),
                },
                has_id: node.attribute("id").is_some(),
                ..Target::default()
            });
            self.nodes.push(node.id());
            index
        });
        &mut self.targets[index]
    }

    pub fn read_smil(&mut self) {
        let moving = elements(self.document).filter(|node| {
            [
                "animate",
                "animateColor",
                "animateMotion",
                "animateTransform",
                "set",
            ]
            .contains(&node.tag_name().name())
        });
        let moving: Vec<_> = moving.take(TRACKS).collect();
        if moving.is_empty() {
            return;
        }
        let plans: Vec<_> = moving.iter().map(|&node| plan(node)).collect();
        let plain = std::mem::take(&mut self.sheet.plain);
        let sheet = StyleSheet::parse(&plain);
        let spans = spans(&plans.iter().map(|(plan, _)| plan).collect::<Vec<_>>());
        for ((&node, (_, length)), spans) in moving.iter().zip(&plans).zip(spans) {
            let Some(last) = spans.last() else { continue };
            let clock = Clock::Spans(Spans {
                wraps: spans.len() > 1 && last.begin > HORIZON / 2.,
                spans,
                length: *length,
                freezes: node.attribute("fill") == Some("freeze"),
            });
            let link = node
                .attributes()
                .find(|attribute| attribute.name() == "href");
            let owner = match link {
                Some(link) => {
                    let id = link.value().trim_start_matches('#');
                    elements(self.document).find(|node| node.attribute("id") == Some(id))
                }
                None => node.parent_element(),
            };
            let Some(owner) = owner else { continue };
            let said = said(owner, &sheet);
            if let Some(track) = track(self.document, node, owner, &said, clock) {
                self.room = spend(self.room, track.values.size());
                if self.room.is_none() {
                    break;
                }
                self.target(owner, &said).tracks.push(track);
            }
        }
        self.sheet.plain = plain;
    }

    /// 元の文字の、動く所を空けたもの。動くものがなければ `None`。
    pub fn finish(mut self, svg: &str) -> Option<Motion> {
        let tracks = self.targets.iter().flat_map(|target| &target.tracks);
        let is_over = self.room.is_none() || tracks.clone().count() > TRACKS;
        if self.targets.is_empty() || is_over {
            return None;
        }
        let end = tracks.map(|track| track.clock.end()).fold(0., f64::max);
        let mut edits: Vec<(Range<usize>, String, Option<usize>)> = Vec::new();
        for (index, id) in self.nodes.iter().enumerate() {
            let node = self.document.get_node(*id)?;
            let target = &mut self.targets[index];
            target.moves =
                (target.tracks.iter()).any(|track| !matches!(track.values, Values::Text(_)));
            let name = tag(svg, node)?;
            edits.push((name.end..name.end, String::new(), Some(index)));
            for attribute in node.attributes() {
                let name = attribute.name();
                let is_moved = target.moves && ["transform", "transform-origin"].contains(&name);
                let is_drawn = !STYLED.contains(&name)
                    && target.tracks.iter().any(|track| track.name == name)
                    && !is_moved;
                if is_drawn {
                    let value = attribute.value().to_owned();
                    target.plain.push((name.to_owned(), value));
                }
                if is_drawn || is_moved || name == "style" {
                    edits.push((attribute.range(), String::new(), None));
                }
            }
        }
        // `@keyframes` を残すと、描くたびに、読めないと言われる。
        let mut styles = elements(self.document).filter(|node| node.has_tag_name_of("style"));
        if let Some(first) = styles.next() {
            let name = &svg[tag(svg, first)?];
            let plain = super::escaped(&self.sheet.plain);
            let text = format!("<{name}>{plain}</{name}>");
            edits.push((first.range(), text, None));
            edits.extend(styles.map(|node| (node.range(), String::new(), None)));
        }
        edits.sort_by_key(|(range, ..)| (range.start, range.end));
        let mut pieces = Vec::new();
        let mut text = String::new();
        let mut at = 0;
        for (range, new, target) in edits {
            text.push_str(svg.get(at..range.start)?);
            text.push_str(&new);
            if target.is_some() {
                pieces.push((std::mem::take(&mut text), target));
            }
            at = range.end;
        }
        text.push_str(svg.get(at..)?);
        pieces.push((text, None));
        Some(Motion {
            pieces,
            targets: self.targets,
            end,
        })
    }
}

/// 残りの大きさから引く。足りなければ `None`。
fn spend(room: Option<usize>, size: usize) -> Option<usize> {
    room?.checked_sub(size)
}

trait Tagged {
    fn has_tag_name_of(&self, name: &str) -> bool;
}

impl Tagged for Node<'_, '_> {
    /// 名前空間を問わず、`name` の要素か。
    fn has_tag_name_of(&self, name: &str) -> bool {
        self.tag_name().name() == name
    }
}

fn elements<'a, 'input>(document: &'a Document<'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    document.descendants().filter(Node::is_element)
}

/// `svg` の中の、`node` の名前の所。
fn tag(svg: &str, node: Node) -> Option<Range<usize>> {
    let start = node.range().start;
    // DTD で置き換えた中の要素は、元の文字にない。
    let inside = svg.get(start..)?.strip_prefix('<')?;
    let end = inside.find(|c: char| c.is_whitespace() || c == '>' || c == '/')?;
    Some(start + 1..start + 1 + end)
}

/// `node` への指定。
fn said(node: Node, sheet: &StyleSheet) -> Said {
    let rules = sheet.rules.iter();
    let rules = rules.filter(|rule| rule.selector.matches(&Found(node)));
    let rules = rules.flat_map(|rule| rule.declarations.iter().copied());
    let own = DeclarationTokenizer::from(node.attribute("style").unwrap_or_default());
    rules
        .chain(own)
        .map(|value| (value.name.to_owned(), value.value.to_owned()))
        .collect()
}

/// 動かす前の、`name` の値。
fn base(node: Node, said: &Said, name: &str) -> Option<String> {
    let said = said.iter().rev().find(|(own, _)| own == name);
    if let Some((_, value)) = said {
        return Some(value.clone());
    }
    let own = node.attribute(name);
    if name == "transform" {
        let own = own.and_then(matrix).map(|own| {
            let Transform {
                sx,
                ky,
                kx,
                sy,
                tx,
                ty,
            } = own;
            format!("matrix({sx},{ky},{kx},{sy},{tx},{ty})")
        });
        return own.or_else(|| Some("none".into()));
    }
    let usual = match name {
        "opacity" | "fill-opacity" | "stroke-opacity" | "stop-opacity" | "stroke-width" => "1",
        "stroke-dashoffset" | "x" | "y" | "cx" | "cy" => "0",
        "fill" => "black",
        "visibility" => "visible",
        _ => return own.map(str::to_owned),
    };
    Some(own.unwrap_or(usual).to_owned())
}

/// `transform-origin` の、左右と上下。それぞれ、大きさに対する割合と、足す長さ。
fn origin(text: &str) -> [[f64; 2]; 2] {
    let mut sides = [None; 2];
    for (index, word) in text.split_whitespace().take(2).enumerate() {
        let (side, value) = match word {
            "left" => (0, [0., 0.]),
            "right" => (0, [1., 0.]),
            "top" => (1, [0., 0.]),
            "bottom" => (1, [1., 0.]),
            "center" => (index, [0.5, 0.]),
            _ => match word.strip_suffix('%').map(str::parse) {
                Some(Ok(share)) => (index, [share, 0.].map(|side: f64| side / 100.)),
                _ => (index, [0., value::length(word, 0.).unwrap_or(0.)]),
            },
        };
        // `top left` の順でも書ける。
        let side = if sides[side].is_some() {
            1 - side
        } else {
            side
        };
        sides[side] = Some(value);
    }
    sides.map(|side| side.unwrap_or([0.5, 0.]))
}

/// SMIL の `node` が動く時と、1回の長さ。
fn plan(node: Node) -> (Plan, f64) {
    let read = |name| node.attribute(name).and_then(clock_value);
    let length = read("dur").filter(|&length| length > 0.);
    let length = length.unwrap_or(f64::INFINITY);
    let count = match node.attribute("repeatCount") {
        Some("indefinite") => Some(f64::INFINITY),
        Some(count) => count.parse().ok().filter(|&count: &f64| count > 0.),
        None => None,
    };
    let whole = match node.attribute("repeatDur") {
        Some("indefinite") => Some(f64::INFINITY),
        _ => read("repeatDur"),
    };
    let active = match (count, whole) {
        (Some(count), Some(whole)) => (length * count).min(whole),
        (Some(count), None) => length * count,
        (None, Some(whole)) => whole,
        (None, None) => length,
    };
    let begins = match node.attribute("begin") {
        Some(begin) => Begin::parse(begin),
        None => vec![Begin::At(0.)],
    };
    let plan = Plan {
        id: node.attribute("id").map(str::to_owned),
        begins,
        active,
    };
    (plan, length)
}

/// SMIL の `node` が、`owner` の値を変える動き。読めなければ `None`。
fn track(document: &Document, node: Node, owner: Node, said: &Said, clock: Clock) -> Option<Track> {
    let kind = node.tag_name().name();
    let is_motion = kind == "animateMotion";
    let is_turn = kind == "animateTransform";
    let name = match is_motion || is_turn {
        true => "transform",
        false => node.attribute("attributeName")?.trim(),
    };
    if kind == "set" {
        let value = node.attribute("to")?.to_owned();
        return Some(Track {
            name: name.to_owned(),
            clock,
            times: vec![0.],
            eases: Vec::new(),
            values: Values::Text(vec![value]),
            is_discrete: true,
            is_added: false,
        });
    }
    let turn = node.attribute("type").unwrap_or("translate");
    let own = match (is_motion, is_turn) {
        (true, _) => Some("0 0".to_owned()),
        (_, true) => Some(if turn == "scale" { "1" } else { "0" }.to_owned()),
        _ => base(owner, said, name),
    };
    let mut is_added = node.attribute("additive") == Some("sum");
    let (from, to, by) = (
        node.attribute("from"),
        node.attribute("to"),
        node.attribute("by"),
    );
    let listed = node.attribute("values").map(|values| {
        let values = values.split(';').map(|value| value.trim().to_owned());
        values.collect::<Vec<_>>()
    });
    let mut values = match (listed, from, to, by) {
        (Some(mut values), ..) => {
            // 終わりの `;` は、値ではない。
            if values.len() > 1 && values.last().is_some_and(String::is_empty) {
                values.pop();
            }
            values
        }
        (None, Some(from), Some(to), _) => vec![from.to_owned(), to.to_owned()],
        (None, None, Some(to), _) => vec![own.clone()?, to.to_owned()],
        (None, Some(from), None, Some(by)) => vec![from.to_owned(), value::add(from, by)?],
        (None, None, None, Some(by)) if is_turn => {
            is_added = true;
            vec!["0".to_owned(), by.to_owned()]
        }
        (None, None, None, Some(by)) => vec![own.clone()?, value::add(own.as_deref()?, by)?],
        _ if is_motion => Vec::new(),
        _ => return None,
    };
    if is_added
        && !is_turn
        && !is_motion
        && let Some(own) = &own
    {
        for value in &mut values {
            *value = value::add(own, value).unwrap_or_else(|| value.clone());
        }
    }
    let list = |name| -> Option<Vec<f64>> {
        let numbers = node.attribute(name)?.split(';').map(str::trim);
        let numbers = numbers.filter(|number| !number.is_empty());
        numbers.map(|number| number.parse().ok()).collect()
    };
    let mode = node.attribute("calcMode");
    let is_discrete = mode == Some("discrete");
    let mut places = Vec::new();
    let mut route = None;
    if is_motion {
        let link = node.children().find(|child| child.has_tag_name_of("mpath"));
        let linked = link.and_then(|link| {
            let link = link
                .attributes()
                .find(|attribute| attribute.name() == "href")?;
            let id = link.value().trim_start_matches('#');
            let path = elements(document).find(|node| node.attribute("id") == Some(id))?;
            path.attribute("d")
        });
        let drawn = match linked.or(node.attribute("path")) {
            Some(path) => path.to_owned(),
            None => format!("M{}", values.join("L")),
        };
        route = Some(Route::parse(&drawn)?);
        places = list("keyPoints").unwrap_or_else(|| vec![0., 1.]);
    }
    let count = if is_motion {
        places.len()
    } else {
        values.len()
    };
    if count == 0 {
        return None;
    }
    let even = |index: usize| match is_discrete {
        true => index as f64 / count as f64,
        false => index as f64 / (count.max(2) - 1) as f64,
    };
    let times = list("keyTimes").filter(|times| times.len() == count && times.is_sorted());
    let times = times.unwrap_or_else(|| (0..count).map(even).collect());
    let eases = node
        .attribute("keySplines")
        .filter(|_| mode == Some("spline"));
    let eases = eases.map_or_else(Vec::new, |eases| {
        let eases = eases.split(';').filter(|ease| !ease.trim().is_empty());
        let eases = eases.map(|ease| four(ease).map_or(Ease::Linear, Ease::Bezier));
        eases.collect()
    });
    let values = if let Some(route) = route {
        let facing = match node.attribute("rotate") {
            Some("auto") => Facing::Ahead(0.),
            Some("auto-reverse") => Facing::Ahead(180.),
            Some(angle) => Facing::Still(angle.parse().unwrap_or(0.)),
            None => Facing::Still(0.),
        };
        Values::Route(route, places, facing)
    } else if is_turn {
        Values::Turns(values.iter().map(|value| full(turn, value)).collect())
    } else if name == "d" {
        Values::Text(values.iter().map(|path| value::path(path)).collect())
    } else {
        Values::Text(values)
    };
    Some(Track {
        name: name.to_owned(),
        clock,
        times,
        eases,
        values,
        is_discrete,
        is_added,
    })
}

/// 省いた数を足した `transform`。数がそろわないと、混ぜられない。
fn full(kind: &str, value: &str) -> String {
    let numbers = value.split([' ', ',', '\n', '\t']);
    let mut numbers: Vec<_> = numbers.filter(|number| !number.is_empty()).collect();
    let first = numbers.first().copied().unwrap_or("0");
    match kind {
        "translate" => numbers.resize(2, "0"),
        "scale" => numbers.resize(2, first),
        "rotate" => numbers.resize(3, "0"),
        _ => {}
    }
    format!("{kind}({})", numbers.join(" "))
}
