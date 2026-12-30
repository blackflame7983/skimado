//! 文字の書体と、文字ごとの幅。
//!
//! タイルの中身は、描く前に、入る大きさと切る所を決める。幅を見積もるために、書体と一緒に持ち回る。

use std::sync::{Arc, Mutex, PoisonError};

use gpui::{Font, FontId, FontWeight, Pixels, TextRun, TextSystem, WindowTextSystem, font, px};

use crate::text::{self, Language};

/// 幅の表を、下の `known_width` に持っている書体。
const KNOWN: &str = "Yu Gothic UI";
/// 省略記号。入りきらない文字の代わりに、末尾に付ける。
const ELLIPSIS: &str = "…";

/// 何も選んでいないときの書体。
pub fn usual() -> &'static str {
    match text::language() {
        Language::Japanese | Language::English => KNOWN,
        // 日本語の書体には簡体字の一部がなく、代わりの書体が1文字ずつ混ざる。
        Language::SimplifiedChinese => "Microsoft YaHei UI",
    }
}

/// 書体の名前と、幅の表。表は、プログラムが終わるまで残す。
#[derive(Clone, Copy)]
pub struct Face {
    pub name: &'static str,
    /// `KNOWN` なら `None`。見て決めた、少し広めの幅を使う。
    table: Option<&'static Table>,
}

/// 大きさを 1 としたときの、測った長さ。
struct Table {
    /// 空白から `~` まで。
    ascii: [f32; 95],
    /// 句読点、ひらがな、カタカナ。`、` から `ヿ` まで。
    kana: [f32; 255],
    /// ほかの、よく使う記号。
    marks: Vec<(char, f32)>,
    /// 漢字と、表にない文字。
    other: f32,
    /// ベースラインより上と下の長さの差の、半分。
    rise: f32,
}

const FIRST_KANA: char = '\u{3001}';
const MARKS: [char; 9] = ['°', '…', '―', '–', '—', '“', '”', '’', '×'];

impl Table {
    /// `width` は、1文字の幅を測る。
    fn new(width: impl Fn(char) -> f32, rise: f32) -> Self {
        // 数字の幅が違う書体もある。いちばん広いものにそろえないと、毎秒変わる数字が左右に動く。
        let digit = ('0'..='9').map(&width).fold(0., f32::max);
        let width = |letter: char| match letter {
            '0'..='9' => digit,
            _ => width(letter),
        };
        let from = |first: char, index: usize| {
            let letter = char::from_u32(first as u32 + index as u32);
            letter.map_or(1., width)
        };
        Self {
            ascii: std::array::from_fn(|index| from(' ', index)),
            kana: std::array::from_fn(|index| from(FIRST_KANA, index)),
            marks: MARKS.map(|mark| (mark, width(mark))).into(),
            // 漢字は、どれも同じ幅。代わりの書体で書く文字のために、大きさよりは狭くしない。
            other: width('漢').max(1.),
            rise,
        }
    }

    fn width(&self, letter: char) -> f32 {
        let place = |first: char| (letter as usize).checked_sub(first as usize);
        let known = place(' ')
            .and_then(|index| self.ascii.get(index))
            .or_else(|| self.kana.get(place(FIRST_KANA)?));
        let marks = || self.marks.iter().find(|(mark, _)| *mark == letter);
        let known = known.copied().or_else(|| Some(marks()?.1));
        known.unwrap_or(self.other)
    }
}

impl Default for Face {
    fn default() -> Self {
        Self {
            name: KNOWN,
            table: None,
        }
    }
}

/// 表の中身は長いので、名前だけを出す。
impl std::fmt::Debug for Face {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Face({})", self.name)
    }
}

impl Face {
    /// `name` の書体。初めて使うときだけ、幅を測る。
    ///
    /// この PC に入っていなければ、GPUI が代わりに使う書体の幅になる。
    pub fn of(name: &'static str, system: &Arc<TextSystem>) -> Self {
        static MEASURED: Mutex<Vec<Face>> = Mutex::new(Vec::new());
        if name == KNOWN {
            return Self::default();
        }
        let mut known = MEASURED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(face) = known.iter().find(|face| face.name == name) {
            return *face;
        }
        // 同じ書体は1回しか測らないので、増え続けない。
        let table = Box::leak(Box::new(measure(name, system)));
        let face = Self {
            name,
            table: Some(table),
        };
        known.push(face);
        face
    }

    /// `text` を1行で書くのに要る幅。実際の幅より、少し大きい。
    pub fn width(&self, text: &str, size: Pixels) -> Pixels {
        let letter = |letter| match self.table {
            Some(table) => table.width(letter),
            None => known_width(letter),
        };
        size * text.chars().map(letter).sum::<f32>()
    }

    /// `text` を、幅 `most` に収まる長さに切る。切ったら、末尾に省略記号を付ける。
    ///
    /// 1文字も入らなければ、省略記号だけを返す。
    pub fn clip(&self, text: &str, size: Pixels, most: Pixels) -> String {
        if self.width(text, size) <= most {
            return text.to_owned();
        }
        let rest = most - self.width(ELLIPSIS, size);
        if rest < px(0.) {
            // 省略記号も入らない。呼ぶ側が、その文字を省く。
            return String::new();
        }
        let mut kept = 0;
        let mut used = px(0.);
        for (at, letter) in text.char_indices() {
            used += self.width(letter.encode_utf8(&mut [0; 4]), size);
            if used > rest {
                break;
            }
            kept = at + letter.len_utf8();
        }
        format!("{}{ELLIPSIS}", &text[..kept])
    }

    /// 行の中央にそろえた大きい文字と小さい文字の、下の端をそろえるために、小さい方を下げる長さ。
    pub fn baseline_shift(&self, large: Pixels, small: Pixels) -> Pixels {
        // Yu Gothic UI なら 0.414。
        (large - small) * self.table.map_or(0.414, |table| table.rise)
    }
}

/// `KNOWN` の、大きさを 1 としたときの幅。
fn known_width(letter: char) -> f32 {
    match letter {
        '.' | ':' => 0.245,
        ',' | ';' | '·' => 0.25,
        ' ' | 'i' | 'j' | 'l' | '\'' => 0.28,
        'I' | '!' | '|' | '`' => 0.32,
        '(' | ')' | '[' | ']' | '{' | '}' => 0.35,
        '°' | 'f' | 'r' | 't' => 0.38,
        '/' | '-' | '_' | 'J' => 0.42,
        's' => 0.44,
        'c' | 'z' | '?' | '"' | '*' => 0.48,
        'a' | 'e' | 'k' | 'v' | 'x' | 'y' | 'E' | 'F' | 'L' => 0.55,
        '0'..='9' | '$' | '\\' => 0.58,
        'b' | 'd' | 'g' | 'h' | 'n' | 'o' | 'p' | 'q' | 'u' | '#' => 0.62,
        'B' | 'C' | 'K' | 'P' | 'R' | 'S' | 'T' | 'X' | 'Y' | 'Z' => 0.63,
        'A' | 'D' | 'G' | 'U' | 'V' | '+' | '<' | '=' | '>' | '^' | '~' => 0.72,
        'H' | 'N' | 'O' | 'Q' | 'w' => 0.79,
        '%' | '&' => 0.84,
        'm' => 0.91,
        'M' | 'W' | '@' => 0.97,
        'ァ'..='ヿ' => 0.77,
        _ => 1.,
    }
}

/// `name` の書体の表。見出しと数字に使う太さも測り、広いほうを採る。
fn measure(name: &'static str, system: &Arc<TextSystem>) -> Table {
    const SIZE: Pixels = px(100.);
    /// 文字の間の詰め方や、丸めで足りなくならないための、余り。
    const SPARE: f32 = 1.02;
    let normal = font(name);
    let strong = Font {
        weight: FontWeight::SEMIBOLD,
        ..normal.clone()
    };
    let weights: [FontId; 2] = [&normal, &strong].map(|font| system.resolve_font(font));
    let width = |letter| {
        // 書体にない文字は、代わりの書体の幅になる。
        let widths = weights.map(|id| system.layout_width(id, SIZE, letter));
        widths[0].max(widths[1]) / SIZE * SPARE
    };
    // 行間の余りも、描くときの位置に効く。`TextSystem` からは読めないので、並べて測る。
    let run = TextRun {
        len: 1,
        font: strong,
        ..TextRun::default()
    };
    let line = WindowTextSystem::new(system.clone()).layout_line("0", SIZE, &[run], None);
    Table::new(width, (line.ascent - line.descent) / SIZE / 2.)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// 数字とかなの広い、BIZ UDPゴシックに近い書体。
    pub fn wide() -> Face {
        let width = |letter: char| match letter {
            '.' | ':' | ' ' => 0.35,
            _ if letter.is_ascii() => 0.8,
            _ => 1.02,
        };
        Face {
            name: "wide",
            table: Some(Box::leak(Box::new(Table::new(width, 0.38)))),
        }
    }

    #[test]
    fn long_text_is_cut_with_an_ellipsis() {
        let size = px(20.);
        for face in [Face::default(), wide()] {
            let fits = |text: &str, most: f32| {
                face.width(&face.clip(text, size, px(most)), size) <= px(most + 0.01)
            };
            assert_eq!(face.clip("会議", size, px(100.)), "会議");
            assert!(
                face.clip("来週の企画の打ち合わせ", size, px(100.))
                    .ends_with('…')
            );
            assert_eq!(face.clip("会議", size, px(21.)), "…");
            assert_eq!(face.clip("会議", size, px(5.)), "");
            for most in (0..300).map(|most| most as f32) {
                assert!(fits("Weekly レビュー 12/24", most), "{most}");
            }
        }
        let cut = Face::default().clip("来週の企画の打ち合わせ", size, px(100.));
        assert_eq!(cut, "来週の企…");
    }

    #[test]
    fn table_knows_every_kind_of_letter() {
        let table = Table::new(|letter| letter as u32 as f32, 0.);
        for letter in [' ', '~', '、', 'あ', 'ー', 'ヿ', '…', '°'] {
            assert_eq!(table.width(letter), letter as u32 as f32, "{letter}");
        }
        // 表にないものは、漢字と同じ幅。
        for letter in ['漢', '\u{7f}', '\u{3100}', '😀'] {
            assert_eq!(table.width(letter), '漢' as u32 as f32, "{letter}");
        }
        for letter in '0'..='9' {
            assert_eq!(table.width(letter), '9' as u32 as f32, "いちばん広い数字");
        }
    }
}
