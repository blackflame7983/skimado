//! いつ、どこまで進んでいるか。時刻は、どれも秒。

/// 1つの値が変わる速さ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ease {
    Linear,
    Bezier([f64; 4]),
    /// 分ける数と、最初と最後に止まるか。
    Steps(u32, bool, bool),
}

impl Ease {
    pub const EASE: Self = Self::Bezier([0.25, 0.1, 0.25, 1.]);

    /// `cubic-bezier(…)` のような、CSS の書き方。知らないものは `None`。
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        Some(match text {
            "linear" => Self::Linear,
            "ease" => Self::EASE,
            "ease-in" => Self::Bezier([0.42, 0., 1., 1.]),
            "ease-out" => Self::Bezier([0., 0., 0.58, 1.]),
            "ease-in-out" => Self::Bezier([0.42, 0., 0.58, 1.]),
            "step-start" => Self::Steps(1, false, true),
            "step-end" => Self::Steps(1, true, false),
            _ => {
                let (name, rest) = text.split_once('(')?;
                let inside = rest.strip_suffix(')')?;
                match name.trim() {
                    "cubic-bezier" => Self::Bezier(four(inside)?),
                    "steps" => {
                        let (count, jump) = inside.split_once(',').unwrap_or((inside, "end"));
                        let count = count.trim().parse().ok().filter(|&count| count > 0)?;
                        let (holds_start, holds_end) = match jump.trim() {
                            "start" | "jump-start" => (false, true),
                            "jump-none" => (true, true),
                            "jump-both" => (false, false),
                            _ => (true, false),
                        };
                        Self::Steps(count, holds_start, holds_end)
                    }
                    "linear" => Self::Linear,
                    _ => return None,
                }
            }
        })
    }

    pub fn at(self, x: f64) -> f64 {
        match self {
            Self::Linear => x,
            Self::Bezier([x1, y1, x2, y2]) => {
                if x <= 0. || x >= 1. {
                    return x.clamp(0., 1.);
                }
                let curve = |a: f64, b: f64, t: f64| {
                    let u = 1. - t;
                    3. * u * u * t * a + 3. * u * t * t * b + t * t * t
                };
                let (mut low, mut high) = (0., 1.);
                for _ in 0..24 {
                    let middle = (low + high) / 2.;
                    match curve(x1, x2, middle) < x {
                        true => low = middle,
                        false => high = middle,
                    }
                }
                curve(y1, y2, low)
            }
            Self::Steps(count, holds_start, holds_end) => {
                let count = f64::from(count);
                let step = (x * count).floor().min(count - 1.) + f64::from(!holds_start);
                let last = count - 1. + f64::from(!holds_start) + f64::from(!holds_end);
                // `x` が 1 のときは、どの分け方でも終わり。
                match x >= 1. || last <= 0. {
                    true => 1.,
                    false => step / last,
                }
            }
        }
    }
}

/// `keySplines` の1つ。
pub fn four(text: &str) -> Option<[f64; 4]> {
    let numbers = text.split([',', ' ', '\n', '\t']);
    let numbers = numbers.filter(|number| !number.is_empty());
    let numbers: Option<Vec<f64>> = numbers.map(|number| number.parse().ok()).collect();
    let [x1, y1, x2, y2] = numbers?.try_into().ok()?;
    Some([f64::clamp(x1, 0., 1.), y1, f64::clamp(x2, 0., 1.), y2])
}

/// CSS のアニメーションの時計。
#[derive(Debug, Clone, PartialEq)]
pub struct Cycle {
    pub length: f64,
    pub delay: f64,
    /// 終わらなければ、無限大。
    pub count: f64,
    pub is_reversed: bool,
    pub alternates: bool,
    /// 始まる前と、終わったあとにも効くか。
    pub holds: [bool; 2],
}

impl Cycle {
    fn at(&self, time: f64) -> Option<f64> {
        let local = time - self.delay;
        let whole = self.length * self.count;
        let turns = if local < 0. {
            self.holds[0].then_some(0.)?
        } else if local >= whole {
            self.holds[1].then_some(self.count)?
        } else {
            local / self.length
        };
        // 終わりは、次の回の始まりではなく、最後の回の終わり。
        let is_end = local >= whole && turns > 0. && turns.fract() == 0.;
        let (turn, share) = match is_end {
            true => (turns - 1., 1.),
            false => (turns.floor(), turns.fract()),
        };
        let is_back = self.is_reversed != (self.alternates && turn % 2. == 1.);
        Some(if is_back { 1. - share } else { share })
    }
}

/// SMIL のアニメーションが動いている間。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub begin: f64,
    pub end: f64,
}

/// SMIL の時計。始まりは、ほかのアニメーションから決まることがある。
#[derive(Debug, Clone, PartialEq)]
pub struct Spans {
    /// 早い順。
    pub spans: Vec<Span>,
    /// 1回の長さ。`set` では、無限大のこともある。
    pub length: f64,
    /// 終わった値のまま残るか。
    pub freezes: bool,
    /// 互いに始め合って、終わらないか。`HORIZON` ごとに、最初に戻る。
    pub wraps: bool,
}

impl Spans {
    fn at(&self, time: f64) -> Option<f64> {
        let time = if self.wraps { time % HORIZON } else { time };
        let next = self.spans.partition_point(|span| span.begin <= time);
        let span = self.spans[..next].last()?;
        let is_over = time >= span.end;
        if is_over && !self.freezes {
            return None;
        }
        let turns = (time.min(span.end) - span.begin) / self.length;
        Some(match is_over && turns > 0. && turns.fract() < 1e-9 {
            true => 1.,
            false => turns.fract(),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Clock {
    Cycle(Cycle),
    Spans(Spans),
}

impl Clock {
    /// 1回の中の、進んだ割合。効いていなければ `None`。
    pub fn at(&self, time: f64) -> Option<f64> {
        match self {
            Self::Cycle(cycle) => cycle.at(time),
            Self::Spans(spans) => spans.at(time),
        }
    }

    /// これより先は、もう変わらない時刻。終わらなければ、無限大。
    pub fn end(&self) -> f64 {
        match self {
            Self::Cycle(cycle) => cycle.delay + cycle.length * cycle.count,
            Self::Spans(spans) if spans.wraps => f64::INFINITY,
            Self::Spans(spans) => spans.spans.last().map_or(0., |span| match spans.length {
                length if length.is_infinite() => span.begin,
                _ => span.end,
            }),
        }
    }
}

/// `begin` に書いた、始まる時。
#[derive(Debug, Clone, PartialEq)]
pub enum Begin {
    At(f64),
    /// この番号のアニメーションが、始まってからか、終わってからの秒。
    After {
        id: String,
        is_end: bool,
        offset: f64,
    },
}

impl Begin {
    /// 押したときのような、画面の操作で始まるものは、除く。
    pub fn parse(text: &str) -> Vec<Self> {
        text.split(';')
            .filter_map(|text| {
                let text = text.trim();
                if let Some(at) = clock_value(text) {
                    return Some(Self::At(at));
                }
                let (id, rest) = text.rsplit_once(".begin").map_or_else(
                    || {
                        text.rsplit_once(".end")
                            .map(|(id, rest)| ((id, true), rest))
                    },
                    |(id, rest)| Some(((id, false), rest)),
                )?;
                let rest: String = rest.split_whitespace().collect();
                let offset = match rest.is_empty() {
                    true => 0.,
                    false => clock_value(&rest)?,
                };
                Some(Self::After {
                    id: id.0.trim().to_owned(),
                    is_end: id.1,
                    offset,
                })
            })
            .collect()
    }
}

/// `1.5s`、`200ms`、`0:01:30` のような長さ。
pub fn clock_value(text: &str) -> Option<f64> {
    let text = text.trim();
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => (-1., rest),
        None => (1., text.strip_prefix('+').unwrap_or(text)),
    };
    let value = if text.contains(':') {
        let parts = text.split(':').map(|part| part.parse::<f64>().ok());
        parts.sum_minutes()?
    } else {
        let split = text.find(|c: char| c.is_ascii_alphabetic());
        let (number, unit) = text.split_at(split.unwrap_or(text.len()));
        let unit = match unit {
            "" | "s" => 1.,
            "ms" => 0.001,
            "min" => 60.,
            "h" => 3600.,
            _ => return None,
        };
        number.trim().parse::<f64>().ok()? * unit
    };
    value.is_finite().then_some(sign * value)
}

trait SumMinutes {
    fn sum_minutes(self) -> Option<f64>;
}

impl<T: Iterator<Item = Option<f64>>> SumMinutes for T {
    fn sum_minutes(mut self) -> Option<f64> {
        self.try_fold(0., |sum, part| Some(sum * 60. + part?))
    }
}

/// 始まる時の決まった、SMIL のアニメーション。
pub struct Plan {
    pub id: Option<String>,
    pub begins: Vec<Begin>,
    /// くり返しも入れた、動いている長さ。
    pub active: f64,
}

/// つながったアニメーションを調べる長さ。秒。これより先は、最初から、くり返す。
pub const HORIZON: f64 = 600.;
/// 調べる回数の上限。短いものがつながった SVG で、終わらなくならないようにする。
const SPANS: usize = 20_000;
/// 始まる時の数の上限。1つのアニメーションに、いくつでも書ける。
const BEGINS: usize = 2_000;

/// 互いに始め合う `plans` の、それぞれが動いている間。
pub fn spans(plans: &[&Plan]) -> Vec<Vec<Span>> {
    let mut spans: Vec<Vec<Span>> = plans.iter().map(|_| Vec::new()).collect();
    let mut waiting = Vec::new();
    let begins = plans.iter().enumerate();
    let begins =
        begins.flat_map(|(index, plan)| plan.begins.iter().map(move |begin| (index, begin)));
    let begins: Vec<_> = begins.take(BEGINS).collect();
    for (index, begin) in &begins {
        if let Begin::At(at) = begin {
            waiting.push((*at, *index));
        }
    }
    for _ in 0..SPANS {
        let earliest = waiting.iter().enumerate();
        let earliest = earliest.min_by(|(_, a), (_, b)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let Some((place, &(begin, index))) = earliest else {
            break;
        };
        waiting.swap_remove(place);
        if begin > HORIZON {
            continue;
        }
        let end = begin + plans[index].active;
        if let Some(last) = spans[index].last_mut() {
            if last.begin == begin {
                continue;
            }
            last.end = last.end.min(begin);
        }
        spans[index].push(Span { begin, end });
        let Some(id) = &plans[index].id else { continue };
        for &(other, next) in &begins {
            if let Begin::After {
                id: of,
                is_end,
                offset,
            } = next
                && of == id
            {
                let from = if *is_end { end } else { begin };
                // 自分より前の時刻に戻ると、終わらない。
                if from.is_finite() && from + offset >= begin && waiting.len() < SPANS {
                    waiting.push((from + offset, other));
                }
            }
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn eases_pass_the_known_points() {
        for (text, x, y) in [
            ("linear", 0.3, 0.3),
            ("ease", 0.5, 0.802),
            ("ease-in-out", 0.5, 0.5),
            ("cubic-bezier(0, 0, 1, 1)", 0.25, 0.25),
            ("steps(4)", 0.3, 0.25),
            ("steps(4, end)", 0.99, 0.75),
            ("steps(4, start)", 0.3, 0.5),
            ("steps(4, jump-none)", 0.3, 1. / 3.),
            ("step-end", 0.99, 0.),
        ] {
            let ease = Ease::parse(text).unwrap();
            assert!(close(ease.at(x), y), "{text}: {}", ease.at(x));
            assert_eq!(ease.at(1.), 1., "{text}");
        }
        assert_eq!(Ease::parse("bounce"), None);
    }

    #[test]
    fn cycle_waits_turns_back_and_holds() {
        let cycle = Cycle {
            length: 2.,
            delay: 1.,
            count: 3.,
            is_reversed: false,
            alternates: true,
            holds: [false, true],
        };
        for (time, share) in [
            (0.5, None),
            (1., Some(0.)),
            (2., Some(0.5)),
            (3.5, Some(0.75)),
            (7., Some(1.)),
            (99., Some(1.)),
        ] {
            assert_eq!(cycle.at(time), share, "{time} 秒");
        }
        let forever = Cycle {
            delay: -0.5,
            count: f64::INFINITY,
            alternates: false,
            ..cycle
        };
        assert_eq!(forever.at(0.), Some(0.25));
        assert!(Clock::Cycle(forever).end().is_infinite());
    }

    #[test]
    fn lengths_are_read_in_every_form() {
        for (text, seconds) in [
            ("1.5s", 1.5),
            ("200ms", 0.2),
            ("2min", 120.),
            ("0:01:30", 90.),
            ("-.5s", -0.5),
            ("3", 3.),
        ] {
            assert_eq!(clock_value(text), Some(seconds), "{text}");
        }
        assert_eq!(clock_value("click"), None);
    }

    /// 1つ目と2つ目が、交互に動き続けるもの。
    #[test]
    fn chained_animations_start_each_other() {
        let plan = |id: &str, begin: &str| Plan {
            id: Some(id.into()),
            begins: Begin::parse(begin),
            active: 1.,
        };
        let plans = [
            plan("a", "0; b.end+0.5s"),
            plan("b", "a.end"),
            plan("c", "click"),
        ];
        let spans = spans(&plans.each_ref());
        let begins = |index: usize| {
            let begins = spans[index].iter().take(3).map(|span| span.begin);
            begins.collect::<Vec<_>>()
        };
        assert_eq!(begins(0), [0., 2.5, 5.]);
        assert_eq!(begins(1), [1., 3.5, 6.]);
        assert!(spans[2].is_empty());
        assert!(spans[0].last().unwrap().begin > HORIZON - 3.);
    }
}
