//! 設定画面に出す、タイルの種類と項目の一覧。
//!
//! 設定画面は、ここに書いたものをそのまま並べる。種類や項目を足しても、画面のコードは変えない。

use std::time::Duration;

use super::{system, timer, usage};
use crate::{
    config::{Fit, Kind, Metric, Product, Setting, View, Widget},
    text,
};

/// 設定画面での、種類の見せ方。
pub struct About {
    pub name: &'static str,
    /// Segoe Fluent Icons の文字。
    pub symbol: char,
    /// 足したときの幅と高さ。入らなければ、縮めて置く。
    pub size: (u8, u8),
}

/// タイルを追加するときに選べる種類。
pub const ADDABLE: [Kind; 13] = [
    Kind::Button,
    Kind::Media,
    Kind::Volume,
    Kind::Microphone,
    Kind::Brightness,
    Kind::Clock,
    Kind::Timer,
    Kind::Calendar,
    Kind::Events,
    Kind::Picture,
    Kind::System,
    Kind::Agents,
    Kind::Usage,
];

pub fn about(kind: Kind) -> About {
    let (name, symbol, size) = match kind {
        Kind::Button => (text::kind::button(), '\u{E815}', (1, 2)),
        Kind::Media => (text::kind::media(), '\u{EC4F}', (4, 2)),
        Kind::Clock => (text::kind::clock(), '\u{E823}', (2, 2)),
        Kind::Calendar => (text::kind::calendar(), '\u{E787}', (4, 4)),
        Kind::Events => (text::kind::events(), '\u{E9D5}', (4, 4)),
        Kind::System => (text::kind::system(), '\u{E9D9}', (4, 3)),
        Kind::Volume => (text::kind::volume(), '\u{E767}', (4, 2)),
        Kind::Microphone => (text::kind::microphone(), '\u{E720}', (1, 2)),
        Kind::Brightness => (text::kind::brightness(), '\u{E706}', (3, 2)),
        Kind::Timer => (text::kind::timer(), '\u{E916}', (2, 2)),
        Kind::Agents => (text::kind::agents(), '\u{E99A}', (5, 2)),
        Kind::Usage => (text::kind::usage(), '\u{E9D2}', (3, 2)),
        Kind::Picture => (text::kind::picture(), '\u{E91B}', (3, 2)),
    };
    About { name, symbol, size }
}

/// タイルの1つの項目。
#[derive(Debug, PartialEq)]
pub struct Item {
    /// 設定ファイルに書く名前。
    pub key: &'static str,
    pub label: &'static str,
    /// 今の値。
    pub value: ItemValue,
}

#[derive(Debug, PartialEq)]
pub enum ItemValue {
    /// オンとオフ。`true` か `false` で書く。
    Switch(bool),
    /// 1つだけ選ぶもの。名前と、書く値。今の値がどれでもなければ、`chosen` は `None`。
    One {
        options: Vec<(&'static str, Setting)>,
        chosen: Option<usize>,
    },
    /// 「−」と「＋」で、段を1つずつ動かすもの。今の値と、動かしたあとに書く値。
    Steps {
        shown: String,
        sides: [Option<Setting>; 2],
    },
    /// 並べ替えられる一覧。オンのものだけを、並べた順に、配列で書く。
    List(Vec<Choice>),
}

/// 並べ替えられる一覧の1行。オンのものが、必ず前に並ぶ。
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// 設定ファイルに書く名前。
    pub name: String,
    pub label: String,
    pub is_on: bool,
}

/// `widget` の項目。`drives` は、この PC に固定されたドライブ。
pub fn items(widget: &Widget, drives: &[char]) -> Vec<Item> {
    let switch = |key, label, is_on| Item {
        key,
        label,
        value: ItemValue::Switch(is_on),
    };
    match *widget {
        Widget::Button(_) | Widget::Volume | Widget::Microphone | Widget::Brightness => Vec::new(),
        Widget::Timer(ref minutes) => vec![Item {
            key: "minutes",
            label: text::options::shown_times(),
            value: ItemValue::List(lengths(minutes)),
        }],
        Widget::Media { artwork } => vec![switch("artwork", text::options::cover(), artwork)],
        Widget::Agents { replies } => {
            vec![switch("replies", text::options::last_reply(), replies)]
        }
        Widget::Picture(ref picture) => {
            let fits = [Fit::Cover, Fit::Contain, Fit::Repeat];
            let labels = [
                text::options::fill(),
                text::options::whole(),
                text::options::repeat(),
            ];
            let names = fits.map(|fit| Setting::text(fit.name()));
            let mut items = vec![Item {
                key: "fit",
                label: text::options::fit(),
                value: ItemValue::One {
                    options: labels.into_iter().zip(names).collect(),
                    chosen: fits.iter().position(|fit| *fit == picture.fit),
                },
            }];
            if picture.is_folder() {
                items.push(Item {
                    key: "every",
                    label: text::options::switching(),
                    value: ItemValue::Steps {
                        shown: span(picture.every),
                        sides: around(picture.every).map(|side| side.map(Setting::Minutes)),
                    },
                });
                items.push(switch("shuffle", text::options::shuffle(), picture.shuffle));
            }
            items
        }
        Widget::View(View::Clock { date, seconds }) => vec![
            switch("date", text::options::date(), date),
            switch("seconds", text::options::seconds(), seconds),
        ],
        Widget::View(View::Calendar { holidays, events }) => vec![
            switch("holidays", text::options::holidays(), holidays),
            switch("events", text::options::event_marks(), events),
        ],
        Widget::View(View::Events { location }) => {
            vec![switch("location", text::options::place(), location)]
        }
        Widget::View(View::System(ref metrics)) => vec![Item {
            key: "show",
            label: text::options::items(),
            value: ItemValue::List(choices(metrics, drives)),
        }],
        Widget::View(View::Usage(ref products)) => vec![Item {
            key: "show",
            label: text::options::products(),
            value: ItemValue::List(brands(products)),
        }],
    }
}

/// 設定画面で選べる、次の画像に替えるまでの秒数。
const TURNS: [u32; 8] = [30, 60, 300, 600, 1800, 3600, 21600, 86400];

/// `TURNS` の中で、`seconds` のすぐ前と、すぐ後ろの値。
fn around(seconds: u32) -> [Option<u32>; 2] {
    let before = TURNS.into_iter().rfind(|&turn| turn < seconds);
    let after = TURNS.into_iter().find(|&turn| turn > seconds);
    [before, after]
}

/// 秒数を、割り切れる中でいちばん大きい単位で書く。
fn span(seconds: u32) -> String {
    match seconds {
        _ if seconds % 3600 == 0 => text::date::hours(&seconds / 3600),
        _ if seconds % 60 == 0 => text::date::minutes(&seconds / 60),
        _ => text::date::seconds(seconds),
    }
}

/// 出している `shown` を順番どおりに、出していないものをその後ろに並べる。
fn choices(shown: &[Metric], drives: &[char]) -> Vec<Choice> {
    use Metric::{Cpu, Disk, Gpu, Memory, Network, Vram};
    let all = [Cpu, Gpu, Memory, Vram, Network].into_iter();
    let hidden = all
        .chain(drives.iter().copied().map(Disk))
        .filter(|metric| !shown.contains(metric));
    let choice = |metric: Metric, is_on| Choice {
        name: metric.name(),
        label: system::label(metric),
        is_on,
    };
    shown
        .iter()
        .map(|&metric| choice(metric, true))
        .chain(hidden.map(|metric| choice(metric, false)))
        .collect()
}

/// 出している `shown` を順番どおりに、出していないものをその後ろに並べる。
fn brands(shown: &[Product]) -> Vec<Choice> {
    let hidden = Product::ALL
        .iter()
        .filter(|product| !shown.contains(product));
    let choice = |&product: &Product, is_on| Choice {
        name: product.name().into(),
        label: usage::label(product).into(),
        is_on,
    };
    shown
        .iter()
        .map(|product| choice(product, true))
        .chain(hidden.map(|product| choice(product, false)))
        .collect()
}

/// 設定画面で選べる分数。
const LENGTHS: [u32; 12] = [1, 2, 3, 5, 10, 15, 20, 25, 30, 45, 60, 90];

/// 並べている `shown` を順番どおりに、並べていないものをその後ろに並べる。
fn lengths(shown: &[u32]) -> Vec<Choice> {
    let hidden = LENGTHS.iter().filter(|minutes| !shown.contains(minutes));
    let choice = |&minutes: &u32, is_on| Choice {
        name: minutes.to_string(),
        label: timer::length(Duration::from_secs(u64::from(minutes) * 60)),
        is_on,
    };
    shown
        .iter()
        .map(|minutes| choice(minutes, true))
        .chain(hidden.map(|minutes| choice(minutes, false)))
        .collect()
}

/// 一覧でオンになったものを、設定ファイルに書く形にする。分数は、引用符を付けずに書く。
pub fn written(names: Vec<String>) -> Setting {
    let numbers: Result<Vec<_>, _> = names.iter().map(|name| name.parse()).collect();
    match numbers {
        Ok(numbers) => Setting::Numbers(numbers),
        Err(_) => Setting::List(names),
    }
}

/// `index` の行のスイッチを切り替えたあとに、オンになるもの。最後の1つを消すなら `None`。
pub fn toggled(choices: &[Choice], index: usize) -> Option<Vec<String>> {
    let is_on = |(at, choice): &(usize, &Choice)| choice.is_on != (*at == index);
    let names: Vec<_> = choices
        .iter()
        .enumerate()
        .filter(is_on)
        .map(|(_, choice)| choice.name.clone())
        .collect();
    (!names.is_empty()).then_some(names)
}

/// `from` の行を、`to` の行の場所へ動かしたあとの、オンのもの。
pub fn reordered(choices: &[Choice], from: usize, to: usize) -> Vec<String> {
    let shown = choices.iter().filter(|choice| choice.is_on);
    let mut names: Vec<_> = shown.map(|choice| choice.name.clone()).collect();
    let name = names.remove(from);
    names.insert(to.min(names.len()), name);
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system(metrics: &[Metric], drives: &[char]) -> Vec<Choice> {
        let widget = Widget::View(View::System(metrics.to_vec()));
        match &items(&widget, drives)[..] {
            [
                Item {
                    key: "show",
                    value: ItemValue::List(choices),
                    ..
                },
            ] => choices.clone(),
            items => panic!("{items:?}"),
        }
    }

    fn names(choices: &[Choice], is_on: bool) -> Vec<&str> {
        let chosen = choices.iter().filter(|choice| choice.is_on == is_on);
        chosen.map(|choice| choice.name.as_str()).collect()
    }

    #[test]
    fn shown_metrics_come_first_and_every_drive_can_be_chosen() {
        let choices = system(&[Metric::Vram, Metric::Disk('X'), Metric::Cpu], &['D', 'E']);
        // X は、今つながっていない。
        assert_eq!(names(&choices, true), ["vram", "disk:X", "cpu"]);
        assert_eq!(
            names(&choices, false),
            ["gpu", "memory", "network", "disk:D", "disk:E"]
        );
        assert!(choices[..3].iter().all(|choice| choice.is_on));
        assert_eq!(choices[1].label, "ドライブ X");
    }

    #[test]
    fn lengths_of_the_timer_are_written_as_numbers() {
        let widget = Widget::Timer(vec![7, 25, 3]);
        let items = items(&widget, &[]);
        let ItemValue::List(choices) = &items[0].value else {
            panic!("{items:?}");
        };
        assert_eq!(names(choices, true), ["7", "25", "3"]);
        assert_eq!(choices[0].label, "7 分");
        assert_eq!(choices.last().unwrap().label, "1 時間 30 分");
        assert_eq!(names(choices, false).len(), 10);
        let moved = reordered(choices, 2, 0);
        assert_eq!(written(moved), Setting::Numbers(vec![3, 7, 25]));
        let system = vec!["cpu".to_owned(), "disk:D".to_owned()];
        assert_eq!(written(system.clone()), Setting::List(system));
    }

    #[test]
    fn switched_row_joins_the_shown_ones_at_the_end() {
        let choices = system(&[Metric::Vram, Metric::Cpu], &[]);
        assert_eq!(toggled(&choices, 0).unwrap(), ["cpu"]);
        // gpu、memory、network の順に並んでいる。
        assert_eq!(toggled(&choices, 3).unwrap(), ["vram", "cpu", "memory"]);
        let last = system(&[Metric::Cpu], &[]);
        assert_eq!(toggled(&last, 0), None);
    }

    #[test]
    fn dragged_row_takes_the_place_it_is_dropped_on() {
        let choices = system(&[Metric::Cpu, Metric::Gpu, Metric::Memory], &[]);
        for (from, to, expected) in [
            (0, 2, ["gpu", "memory", "cpu"]),
            (2, 0, ["memory", "cpu", "gpu"]),
            (0, 1, ["gpu", "cpu", "memory"]),
            (1, 1, ["cpu", "gpu", "memory"]),
            // 出していないものの間には置けない。
            (0, 9, ["gpu", "memory", "cpu"]),
        ] {
            assert_eq!(reordered(&choices, from, to), expected, "{from} -> {to}");
        }
    }

    #[test]
    fn turns_move_to_the_next_one_from_any_value() {
        assert_eq!(around(30), [None, Some(60)]);
        assert_eq!(around(600), [Some(300), Some(1800)]);
        // ファイルに書いた、段にない値。
        assert_eq!(around(420), [Some(300), Some(600)]);
        assert_eq!(around(86400), [Some(21600), None]);
    }

    #[test]
    fn spans_are_written_in_the_largest_unit() {
        let spans = [30, 60, 90, 420, 3600, 5400, 86400].map(span);
        let expected = [
            "30 秒",
            "1 分",
            "90 秒",
            "7 分",
            "1 時間",
            "90 分",
            "24 時間",
        ];
        assert_eq!(spans, expected);
    }

    #[test]
    fn every_kind_that_can_be_added_has_its_own_face() {
        let about: Vec<_> = ADDABLE.map(about).into();
        for (index, one) in about.iter().enumerate() {
            assert!(one.size.0 > 0 && one.size.1 > 0);
            for other in &about[..index] {
                assert!(one.name != other.name && one.symbol != other.symbol);
            }
        }
    }
}
