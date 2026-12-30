//! PC のリソース。

use gpui::{Bounds, Pixels, Size, point, px, size};

use super::{
    live::{Gauge, Values},
    part::{self, Align, MIN_TEXT, Part},
};
use crate::{config::Metric, face::Face, platform::system::Reading, text, theme::Theme};

/// 数字の大きさの下限。これで入らない細いタイルだけは、`MIN_TEXT` まで下げる。
const MIN_NUMBER: Pixels = px(16.);
const NUMBER_LINE: f32 = 1.15;
const NAME_LINE: f32 = 1.35;
/// 名前と、右の補足や数字の間。
const SPACE: Pixels = px(8.);
/// 数字と単位の間。
const UNIT_GAP: Pixels = px(2.);

pub fn parts(metrics: &[Metric], values: &Values, tile: Size<Pixels>, theme: &Theme) -> Vec<Part> {
    let inner = part::inner(tile, theme);
    let layout = Layout::fit(theme.face, metrics, inner.size, inner.left() * 2.);
    let cells = layout.cells(inner);
    metrics
        .iter()
        .zip(cells)
        .flat_map(|(&metric, cell)| layout.item(values.gauge(metric), cell, theme))
        .collect()
}

/// すべての項目に使う、並べ方と大きさ。
#[derive(Debug)]
struct Layout {
    columns: usize,
    /// 出す項目の数。入らない分は、後ろから省く。
    count: usize,
    cell: Size<Pixels>,
    gap: Size<Pixels>,
    /// 名前を、数字の左でなく、上に書くか。
    stacked: bool,
    number: Pixels,
}

impl Layout {
    /// `metrics` を、大きさが `area` の所に並べる。`column_gap` は、列と列の間。
    fn fit(face: Face, metrics: &[Metric], area: Size<Pixels>, column_gap: Pixels) -> Self {
        let gap = size(column_gap, (area.height * 0.05).clamp(px(6.), px(24.)));
        let mut count = metrics.len();
        let cell = |count: usize, columns: usize| {
            let side = |length: Pixels, gap: Pixels, cells: usize| {
                (length - gap * (cells - 1) as f32) / cells as f32
            };
            size(
                side(area.width, gap.width, columns),
                side(area.height, gap.height, count.div_ceil(columns)),
            )
        };
        // 名前と数字が、いちばん小さい文字で1行に入るか。
        let fits_line = |width| {
            let needed = |&metric| line_width(face, metric, MIN_NUMBER);
            metrics.iter().all(|metric| needed(metric) <= width)
        };

        let mut columns = 1;
        for next in 2..=count {
            if count.div_ceil(next) == count.div_ceil(columns) {
                continue;
            }
            let (height, width) = (cell(count, columns).height, cell(count, next).width);
            let is_low = height < px(56.) && width >= px(130.);
            let is_cut = height < min_height(false) && fits_line(width);
            if !is_low && !is_cut {
                break;
            }
            columns = next;
        }
        let stacked = !fits_line(cell(count, columns).width);
        let rows = (area.height + gap.height) / (min_height(stacked) + gap.height);
        count = count.min(columns * (rows as usize).max(1));
        let cell = cell(count, columns);

        let (largest, width): (_, fn(Face, Metric, Pixels) -> Pixels) = match stacked {
            false => ((cell.height * 0.5).min(cell.width * 0.2), line_width),
            true => ((cell.height * 0.35).min(cell.width * 0.35), number_width),
        };
        // 数字の大きさは、どの項目も同じにする。
        let mut number = largest.clamp(MIN_NUMBER, px(64.));
        let is_wide = |number| {
            let mut shown = metrics[..count].iter();
            shown.any(|&metric| width(face, metric, number) > cell.width)
        };
        while number > MIN_TEXT && is_wide(number) {
            number = (number - px(1.)).max(MIN_TEXT);
        }
        Self {
            columns,
            count,
            cell,
            gap,
            stacked,
            number,
        }
    }

    /// 出す項目の場所。左上から右へ並べる。
    fn cells(&self, inner: Bounds<Pixels>) -> impl Iterator<Item = Bounds<Pixels>> {
        (0..self.count).map(move |index| {
            let step = self.cell + self.gap;
            let (column, row) = (index % self.columns, index / self.columns);
            let corner = point(step.width * column as f32, step.height * row as f32);
            Bounds::new(inner.origin + corner, self.cell)
        })
    }

    /// 1項目の、名前、補足、数字、棒。
    fn item(&self, gauge: Gauge, cell: Bounds<Pixels>, theme: &Theme) -> Vec<Part> {
        let number = self.number;
        let words = Words::new(gauge.reading);
        let (name_size, line) = (name_size(number), number * NUMBER_LINE);
        // 名前を上に書くほど細いと、名前だけでも入らないことがある。
        let name = theme
            .face
            .clip(&name(gauge.metric), name_size, cell.size.width);
        let above = match self.stacked {
            true => name_size * NAME_LINE,
            false => Pixels::ZERO,
        };
        let (space, bar) = bar(cell.size.height);
        let top = cell.top() + (cell.size.height - above - line - space - bar) / 2.;
        let name_place = Bounds::new(
            point(cell.left(), top),
            size(
                theme.face.width(&name, name_size),
                if self.stacked { above } else { line },
            ),
        );
        let row = Bounds::new(point(cell.left(), top + above), size(cell.size.width, line));
        let track = Bounds::new(
            point(cell.left(), row.bottom() + space),
            size(cell.size.width, bar),
        );

        let mut parts = vec![Part::text(
            name_place,
            Align::Left,
            name,
            name_size,
            theme.muted,
        )];
        let figure = number_width(theme.face, gauge.metric, number);
        if !self.stacked && !words.note.is_empty() {
            let size = (name_size * 0.88).max(MIN_TEXT);
            let left = name_place.right() + name_size * 0.8;
            // いちばん長い文で決めないと、値が変わるたびに、出たり消えたりする。
            let width = theme.face.width(Words::widest(gauge.metric).note, size);
            if left + width + SPACE <= row.right() - figure {
                let place = lowered(theme.face, row, left, width, name_size, size);
                parts.push(Part::text(
                    place,
                    Align::Left,
                    words.note,
                    size,
                    theme.muted,
                ));
            }
        }
        if figure <= row.size.width {
            let unit = unit_size(number);
            let width = theme.face.width(words.unit, unit);
            let mut digits = row;
            if !words.unit.is_empty() {
                let left = row.right() - width;
                let place = lowered(theme.face, row, left, width, number, unit);
                parts.push(Part::text(
                    place,
                    Align::Right,
                    words.unit,
                    unit,
                    theme.muted,
                ));
                digits.size.width -= width + UNIT_GAP;
            }
            let start = row.right() - figure;
            digits.size.width -= start - digits.left();
            digits.origin.x = start;
            parts.push(
                Part::text(digits, Align::Right, words.number, number, theme.text)
                    .weight(theme.strong),
            );
        }
        parts.push(Part::fill(track, theme.track));
        if gauge.bar > 0. {
            let length = (track.size.width * (gauge.bar / 100.)).max(bar);
            let color = match gauge.is_high {
                true => theme.warning,
                false => theme.accent,
            };
            parts.push(Part::fill(
                Bounds::new(track.origin, size(length, bar)),
                color,
            ));
        }
        parts
    }
}

/// `row` の `left` から `width` の所に、大きい文字と下の端をそろえて、小さい文字を書く場所。
fn lowered(
    face: Face,
    row: Bounds<Pixels>,
    left: Pixels,
    width: Pixels,
    large: Pixels,
    small: Pixels,
) -> Bounds<Pixels> {
    // 行の下の端はそのままにして、中央だけを下げる。
    let cut = face.baseline_shift(large, small) * 2.;
    Bounds::new(
        point(left, row.top() + cut),
        size(width, row.size.height - cut),
    )
}

/// 1項目の高さの下限。
fn min_height(stacked: bool) -> Pixels {
    let (space, bar) = bar(Pixels::ZERO);
    let name = match stacked {
        true => name_size(MIN_NUMBER) * NAME_LINE,
        false => Pixels::ZERO,
    };
    name + MIN_NUMBER * NUMBER_LINE + space + bar
}

/// 高さが `height` の項目の、数字と棒の間と、棒の太さ。
fn bar(height: Pixels) -> (Pixels, Pixels) {
    (
        (height * 0.08).clamp(px(3.), px(10.)),
        (height * 0.09).clamp(px(4.), px(12.)),
    )
}

/// 数字が `number` の大きさのときの、名前の大きさ。
fn name_size(number: Pixels) -> Pixels {
    // 小さい数字のときは、差を小さくする。離れて見ると、名前が読めなくなる。
    let least = (number * 0.8).min(px(15.));
    (number * 0.55).max(least).clamp(px(13.), px(24.))
}

fn unit_size(number: Pixels) -> Pixels {
    (number * 0.5).max(MIN_TEXT)
}

/// `metric` の数字と単位に要る幅。値によって変わらない。
fn number_width(face: Face, metric: Metric, number: Pixels) -> Pixels {
    let words = Words::widest(metric);
    face.width(words.number, number) + UNIT_GAP + face.width(words.unit, unit_size(number))
}

/// 名前と数字を1行に書くのに要る幅。
fn line_width(face: Face, metric: Metric, number: Pixels) -> Pixels {
    face.width(&name(metric), name_size(number)) + SPACE + number_width(face, metric, number)
}

/// タイルに書く名前。
pub fn name(metric: Metric) -> String {
    match metric {
        Metric::Cpu => "CPU".into(),
        Metric::Gpu => "GPU".into(),
        Metric::Memory => text::system::memory().into(),
        Metric::Vram => "VRAM".into(),
        Metric::Network => text::system::network().into(),
        Metric::Disk(drive) => format!("{drive}:"),
    }
}

/// 設定画面に出す名前。
pub fn label(metric: Metric) -> String {
    match metric {
        Metric::Disk(drive) => text::system::drive(drive),
        _ => name(metric),
    }
}

/// 値の書き方。
#[derive(Debug, PartialEq)]
struct Words<T> {
    /// 右に大きく書く。
    number: T,
    unit: &'static str,
    /// 名前の横に小さく書く。なければ、空。
    note: T,
}

impl Words<String> {
    fn new(reading: Option<Reading>) -> Self {
        let percent = |percent: f32, note| Self {
            number: percent.to_string(),
            unit: "%",
            note,
        };
        match reading {
            None => Self {
                number: "–".into(),
                unit: "",
                note: String::new(),
            },
            Some(reading @ Reading::Load { temperature, .. }) => percent(
                reading.percent(),
                temperature.map_or_else(String::new, |degrees| format!("{degrees:.0} °C")),
            ),
            Some(reading @ Reading::Amount { used, total }) => {
                percent(reading.percent(), amount(used, total))
            }
            Some(Reading::Traffic { received, sent, .. }) => {
                let ((number, unit), (sent, sent_unit)) = (speed(received), speed(sent));
                // 矢印の文字には、左右に余白がある。
                Self {
                    number: format!("↓{number}"),
                    unit,
                    note: format!("↑{sent} {sent_unit}"),
                }
            }
        }
    }
}

impl Words<&'static str> {
    /// いちばん幅の広い書き方。
    fn widest(metric: Metric) -> Self {
        let (number, unit, note) = match metric {
            Metric::Cpu => ("100", "%", ""),
            Metric::Gpu => ("100", "%", "100 °C"),
            Metric::Memory | Metric::Vram | Metric::Disk(_) => ("100", "%", "99.9 / 99.9 GB"),
            Metric::Network => ("↓99.9", "MB/s", "↑99.9 MB/s"),
        };
        Self { number, unit, note }
    }
}

/// エクスプローラーと同じく、1024 で割っていく。
fn amount(used: u64, total: u64) -> String {
    const GB: f64 = (1_u64 << 30) as f64;
    let (unit, name) = match total as f64 / GB {
        total if total >= 1024. => (GB * 1024., "TB"),
        _ => (GB, "GB"),
    };
    let number = |bytes: u64| short(bytes as f64 / unit);
    format!("{} / {} {name}", number(used), number(total))
}

/// 1秒あたり `bytes` バイトの、数字と単位。回線の速さと同じく、1000 で割っていく。
fn speed(bytes: f64) -> (String, &'static str) {
    // 四捨五入して 1000 KB/s になる値から、MB/s で書く。
    match bytes / 1e3 {
        kilobytes if kilobytes < 999.5 => (format!("{kilobytes:.0}"), "KB/s"),
        kilobytes => (short(kilobytes / 1e3), "MB/s"),
    }
}

/// 小数は1桁まで。3桁の数には付けない。
fn short(number: f64) -> String {
    match number < 99.95 {
        true => format!("{number:.1}"),
        false => format!("{number:.0}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::part::{
            Shape,
            tests::{check, texts, themes, tiles},
        },
        *,
    };

    const GB: u64 = 1 << 30;
    const FOUR: [Metric; 4] = [Metric::Cpu, Metric::Gpu, Metric::Memory, Metric::Vram];
    const SIX: [Metric; 6] = [
        Metric::Cpu,
        Metric::Gpu,
        Metric::Memory,
        Metric::Vram,
        Metric::Network,
        Metric::Disk('C'),
    ];

    /// どの項目も、いちばん幅の広い値になる。
    fn full() -> Values {
        let amount = Reading::Amount {
            used: 99 * GB + GB * 9 / 10,
            total: 99 * GB + GB * 9 / 10,
        };
        let reading = |metric| match metric {
            Metric::Cpu | Metric::Gpu => Reading::Load {
                percent: 100.,
                temperature: (metric == Metric::Gpu).then_some(100.),
            },
            Metric::Memory | Metric::Vram | Metric::Disk(_) => amount,
            Metric::Network => Reading::Traffic {
                received: 88.8e6,
                sent: 88.8e6,
                share: 1.,
            },
        };
        Values::of(&SIX.map(|metric| (metric, Some(reading(metric)))))
    }

    fn shown(metrics: &[Metric], width: f32, height: f32) -> Vec<String> {
        let tile = size(px(width), px(height));
        let parts = parts(metrics, &full(), tile, &Theme::default());
        texts(&parts).into_iter().map(String::from).collect()
    }

    #[test]
    fn rows_turn_into_columns_before_they_get_too_low() {
        let columns = |metrics: &[Metric], width, height| {
            let tile = size(px(width), px(height));
            let inner = part::inner(tile, &Theme::default());
            let layout = Layout::fit(Face::default(), metrics, inner.size, inner.left() * 2.);
            (layout.columns, layout.count)
        };
        // ダッシュボードの 4×4、4×2、2×2、2×4、1×1。
        assert_eq!(columns(&FOUR, 621., 615.), (1, 4));
        assert_eq!(columns(&FOUR, 621., 301.), (2, 4));
        assert_eq!(columns(&FOUR, 305., 301.), (1, 4));
        assert_eq!(columns(&FOUR, 305., 615.), (1, 4));
        assert_eq!(columns(&FOUR[..2], 146., 145.), (1, 2));
        assert_eq!(columns(&SIX, 621., 615.), (1, 6));
        // ドックの 3×2、1×2、2×2、2×1。
        assert_eq!(columns(&FOUR, 462., 208.), (2, 4));
        assert_eq!(columns(&FOUR, 146., 208.), (1, 4));
        assert_eq!(columns(&FOUR[..3], 305., 208.), (1, 3));
        assert_eq!(columns(&FOUR[..2], 305., 98.), (1, 2));
        assert_eq!(columns(&FOUR, 305., 98.), (2, 4), "1列では、入りきらない");
        assert_eq!(columns(&FOUR, 146., 98.), (1, 2), "後ろから省く");
    }

    #[test]
    fn narrow_tiles_write_the_name_above_the_number() {
        // 左右のドックの、1マスの幅。
        assert_eq!(shown(&[Metric::Cpu], 98., 98.), ["CPU", "%", "100"]);
        assert_eq!(
            shown(&[Metric::Network], 98., 98.),
            ["通信", "MB/s", "↓88.8"]
        );
        assert_eq!(shown(&FOUR, 98., 184.).len(), 9, "3項目");
        assert_eq!(
            shown(&[Metric::Network], 64., 64.),
            ["通信"],
            "数字が入らなければ、棒だけ"
        );
    }

    #[test]
    fn notes_are_shown_where_they_fit() {
        let notes = |width, height| -> Vec<_> {
            let words = shown(&SIX, width, height);
            let is_note = |word: &String| word.contains(" / ") || word.contains(['°', '↑']);
            words.into_iter().filter(is_note).collect()
        };
        assert_eq!(
            notes(621., 615.),
            [
                "100 °C",
                "99.9 / 99.9 GB",
                "99.9 / 99.9 GB",
                "↑88.8 MB/s",
                "99.9 / 99.9 GB"
            ]
        );
        assert_eq!(notes(130., 208.), [""; 0]);
    }

    /// 値が変わるたびに、文字の大きさや場所が動かない。
    #[test]
    fn sizes_do_not_follow_the_values() {
        let empty = Values::of(&SIX.map(|metric| (metric, None)));
        let names = |values: &Values| -> Vec<_> {
            let tile = size(px(462.), px(208.));
            let parts = parts(&SIX, values, tile, &Theme::default());
            let is_name = |part: &Part| {
                let names = SIX.map(name);
                matches!(&part.shape, Shape::Text { text, .. } if names.contains(text))
            };
            parts.into_iter().filter(is_name).collect()
        };
        assert_eq!(names(&empty).len(), 6);
        assert_eq!(names(&empty), names(&full()));
    }

    #[test]
    fn bar_is_as_long_as_the_share_and_warns_when_little_is_left() {
        let theme = Theme::default();
        let bars = |percent: Option<f32>| -> Vec<_> {
            let reading = percent.map(|percent| Reading::Load {
                percent,
                temperature: None,
            });
            let values = Values::of(&[(Metric::Cpu, reading)]);
            let tile = size(px(321.), px(208.));
            parts(&[Metric::Cpu], &values, tile, &theme)
                .into_iter()
                .filter_map(|part| match part.shape {
                    Shape::Fill(color) => Some((part.bounds.size.width.as_f32().round(), color)),
                    Shape::Text { .. } | Shape::Plate { .. } => None,
                })
                .collect()
        };
        let track = (297., theme.track);
        assert_eq!(bars(None), [track]);
        assert_eq!(bars(Some(0.4)), [track]);
        assert_eq!(bars(Some(1.)), [track, (12., theme.accent)], "丸い端だけ");
        assert_eq!(bars(Some(50.)), [track, (149., theme.accent)]);
        assert_eq!(bars(Some(95.)), [track, (282., theme.warning)]);
        assert_eq!(bars(Some(100.)), [track, (297., theme.warning)]);
    }

    #[test]
    fn values_are_written_in_short() {
        let words = |reading| {
            let words = Words::new(reading);
            (words.number + words.unit, words.note)
        };
        let load = |percent, temperature| {
            words(Some(Reading::Load {
                percent,
                temperature,
            }))
        };
        assert_eq!(words(None), ("–".into(), String::new()));
        assert_eq!(load(17.6, None), ("18%".into(), String::new()));
        assert_eq!(load(7., Some(53.4)), ("7%".into(), "53 °C".into()));
        let tenth = GB / 10;
        for (used, total, percent, note) in [
            (231 * tenth, 311 * tenth, "74%", "23.1 / 31.1 GB"),
            (0, 8 * GB, "0%", "0.0 / 8.0 GB"),
            (99 * GB, 476 * GB, "21%", "99.0 / 476 GB"),
            (1229 * GB, 2048 * GB, "60%", "1.2 / 2.0 TB"),
            (GB, 1023 * GB, "0%", "1.0 / 1023 GB"),
        ] {
            let amount = words(Some(Reading::Amount { used, total }));
            assert_eq!(amount, (percent.into(), note.into()));
        }
    }

    #[test]
    fn speeds_are_divided_by_1000() {
        for (bytes, expected) in [
            (0., "0 KB/s"),
            (499., "0 KB/s"),
            (12_300., "12 KB/s"),
            (999_499., "999 KB/s"),
            (999_500., "1.0 MB/s"),
            (12_340_000., "12.3 MB/s"),
            (99_949_000., "99.9 MB/s"),
            (99_950_000., "100 MB/s"),
        ] {
            let (number, unit) = speed(bytes);
            assert_eq!(format!("{number} {unit}"), expected);
        }
    }

    #[test]
    fn nothing_sticks_out_or_overlaps() {
        for theme in themes() {
            let values = full();
            for tile in tiles() {
                for metrics in [&SIX[..], &FOUR, &SIX[4..], &SIX[2..3], &SIX[4..5]] {
                    let parts = parts(metrics, &values, tile, &theme);
                    assert!(!parts.is_empty());
                    check(&parts, tile, &theme);
                }
            }
        }
    }
}
