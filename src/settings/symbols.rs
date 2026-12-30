//! ボタンに描ける絵の一覧。

use crate::text;

/// Segoe Fluent Icons の文字。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Symbol {
    pub glyph: char,
    pub name: &'static str,
    /// 探すときの、別の言葉。空白で区切る。
    pub words: &'static str,
}

/// 名前と、探すときの別の言葉。
type Words = fn() -> [&'static str; 2];

/// 種類ごとの見出しと、絵。
pub fn groups() -> impl Iterator<Item = (&'static str, Vec<Symbol>)> {
    SYMBOLS.iter().map(|(heading, symbols)| {
        let symbols = symbols.iter().map(|&(glyph, words)| {
            let [name, words] = words();
            Symbol { glyph, name, words }
        });
        (heading(), symbols.collect())
    })
}

const SYMBOLS: [(text::Label, &[(char, Words)]); 7] = [
    (
        text::symbols::sounds,
        &[
            ('\u{E768}', text::symbols::ue768),
            ('\u{E769}', text::symbols::ue769),
            ('\u{E71A}', text::symbols::ue71a),
            ('\u{E892}', text::symbols::ue892),
            ('\u{E893}', text::symbols::ue893),
            ('\u{EB9E}', text::symbols::ueb9e),
            ('\u{EB9D}', text::symbols::ueb9d),
            ('\u{E8B1}', text::symbols::ue8b1),
            ('\u{E8EE}', text::symbols::ue8ee),
            ('\u{E767}', text::symbols::ue767),
            ('\u{E74F}', text::symbols::ue74f),
            ('\u{E720}', text::symbols::ue720),
            ('\u{F781}', text::symbols::uf781),
            ('\u{E7F6}', text::symbols::ue7f6),
            ('\u{E95B}', text::symbols::ue95b),
            ('\u{E7F5}', text::symbols::ue7f5),
            ('\u{E8D6}', text::symbols::ue8d6),
            ('\u{E93C}', text::symbols::ue93c),
            ('\u{E9E9}', text::symbols::ue9e9),
            ('\u{E7C8}', text::symbols::ue7c8),
        ],
    ),
    (
        text::symbols::places,
        &[
            ('\u{E714}', text::symbols::ue714),
            ('\u{E722}', text::symbols::ue722),
            ('\u{E8AA}', text::symbols::ue8aa),
            ('\u{E8B2}', text::symbols::ue8b2),
            ('\u{E786}', text::symbols::ue786),
            ('\u{E7F4}', text::symbols::ue7f4),
            ('\u{EC05}', text::symbols::uec05),
            ('\u{E7B3}', text::symbols::ue7b3),
            ('\u{E931}', text::symbols::ue931),
            ('\u{EB9F}', text::symbols::ueb9f),
            ('\u{E8B9}', text::symbols::ue8b9),
            ('\u{E81E}', text::symbols::ue81e),
        ],
    ),
    (
        text::symbols::work,
        &[
            ('\u{E717}', text::symbols::ue717),
            ('\u{E778}', text::symbols::ue778),
            ('\u{E8BD}', text::symbols::ue8bd),
            ('\u{E90A}', text::symbols::ue90a),
            ('\u{E715}', text::symbols::ue715),
            ('\u{E77B}', text::symbols::ue77b),
            ('\u{E716}', text::symbols::ue716),
            ('\u{E902}', text::symbols::ue902),
            ('\u{EA8F}', text::symbols::uea8f),
            ('\u{E789}', text::symbols::ue789),
            ('\u{E72D}', text::symbols::ue72d),
            ('\u{ED54}', text::symbols::ued54),
            ('\u{F4AA}', text::symbols::uf4aa),
            ('\u{E8E1}', text::symbols::ue8e1),
            ('\u{E8E0}', text::symbols::ue8e0),
            ('\u{EB51}', text::symbols::ueb51),
            ('\u{EB52}', text::symbols::ueb52),
            ('\u{E734}', text::symbols::ue734),
            ('\u{E735}', text::symbols::ue735),
        ],
    ),
    (
        text::symbols::people,
        &[
            ('\u{E8B7}', text::symbols::ue8b7),
            ('\u{E8A5}', text::symbols::ue8a5),
            ('\u{E70F}', text::symbols::ue70f),
            ('\u{E70B}', text::symbols::ue70b),
            ('\u{E82D}', text::symbols::ue82d),
            ('\u{E8FD}', text::symbols::ue8fd),
            ('\u{EADF}', text::symbols::ueadf),
            ('\u{E9F9}', text::symbols::ue9f9),
            ('\u{E74E}', text::symbols::ue74e),
            ('\u{E74D}', text::symbols::ue74d),
            ('\u{E8C8}', text::symbols::ue8c8),
            ('\u{E77F}', text::symbols::ue77f),
            ('\u{E8C6}', text::symbols::ue8c6),
            ('\u{E7A7}', text::symbols::ue7a7),
            ('\u{E7A6}', text::symbols::ue7a6),
            ('\u{E721}', text::symbols::ue721),
            ('\u{E749}', text::symbols::ue749),
            ('\u{E8FE}', text::symbols::ue8fe),
            ('\u{E71B}', text::symbols::ue71b),
            ('\u{E896}', text::symbols::ue896),
            ('\u{E898}', text::symbols::ue898),
            ('\u{E718}', text::symbols::ue718),
            ('\u{E8EC}', text::symbols::ue8ec),
            ('\u{E790}', text::symbols::ue790),
            ('\u{E771}', text::symbols::ue771),
            ('\u{E8C1}', text::symbols::ue8c1),
        ],
    ),
    (
        text::symbols::devices,
        &[
            ('\u{E71D}', text::symbols::ue71d),
            ('\u{E8EF}', text::symbols::ue8ef),
            ('\u{E787}', text::symbols::ue787),
            ('\u{E823}', text::symbols::ue823),
            ('\u{E916}', text::symbols::ue916),
            ('\u{E81C}', text::symbols::ue81c),
            ('\u{E756}', text::symbols::ue756),
            ('\u{E943}', text::symbols::ue943),
            ('\u{EC7A}', text::symbols::uec7a),
            ('\u{E90F}', text::symbols::ue90f),
            ('\u{E713}', text::symbols::ue713),
            ('\u{E7FC}', text::symbols::ue7fc),
            ('\u{EA86}', text::symbols::uea86),
            ('\u{E9D9}', text::symbols::ue9d9),
            ('\u{E950}', text::symbols::ue950),
            ('\u{EDA2}', text::symbols::ueda2),
            ('\u{E88E}', text::symbols::ue88e),
            ('\u{E7F8}', text::symbols::ue7f8),
            ('\u{E977}', text::symbols::ue977),
            ('\u{E765}', text::symbols::ue765),
            ('\u{E962}', text::symbols::ue962),
            ('\u{E701}', text::symbols::ue701),
            ('\u{E702}', text::symbols::ue702),
            ('\u{E72E}', text::symbols::ue72e),
            ('\u{E785}', text::symbols::ue785),
            ('\u{E8D7}', text::symbols::ue8d7),
            ('\u{EA18}', text::symbols::uea18),
            ('\u{E83F}', text::symbols::ue83f),
            ('\u{E7E8}', text::symbols::ue7e8),
            ('\u{F3B1}', text::symbols::uf3b1),
            ('\u{E72C}', text::symbols::ue72c),
        ],
    ),
    (
        text::symbols::marks,
        &[
            ('\u{E740}', text::symbols::ue740),
            ('\u{E8A7}', text::symbols::ue8a7),
            ('\u{E7C4}', text::symbols::ue7c4),
            ('\u{E8A9}', text::symbols::ue8a9),
            ('\u{E700}', text::symbols::ue700),
            ('\u{E711}', text::symbols::ue711),
            ('\u{E710}', text::symbols::ue710),
            ('\u{E73E}', text::symbols::ue73e),
            ('\u{E72B}', text::symbols::ue72b),
            ('\u{E72A}', text::symbols::ue72a),
            ('\u{E74A}', text::symbols::ue74a),
            ('\u{E74B}', text::symbols::ue74b),
            ('\u{E8AB}', text::symbols::ue8ab),
            ('\u{E8CB}', text::symbols::ue8cb),
            ('\u{E7AD}', text::symbols::ue7ad),
        ],
    ),
    (
        text::symbols::other,
        &[
            ('\u{E80F}', text::symbols::ue80f),
            ('\u{E774}', text::symbols::ue774),
            ('\u{E753}', text::symbols::ue753),
            ('\u{E706}', text::symbols::ue706),
            ('\u{E708}', text::symbols::ue708),
            ('\u{E9CA}', text::symbols::ue9ca),
            ('\u{E82F}', text::symbols::ue82f),
            ('\u{E945}', text::symbols::ue945),
            ('\u{E707}', text::symbols::ue707),
            ('\u{E804}', text::symbols::ue804),
            ('\u{E7C0}', text::symbols::ue7c0),
            ('\u{E709}', text::symbols::ue709),
            ('\u{E7BF}', text::symbols::ue7bf),
            ('\u{E719}', text::symbols::ue719),
            ('\u{E8C7}', text::symbols::ue8c7),
            ('\u{EC32}', text::symbols::uec32),
            ('\u{E95E}', text::symbols::ue95e),
            ('\u{E7BE}', text::symbols::ue7be),
            ('\u{E731}', text::symbols::ue731),
            ('\u{E7C1}', text::symbols::ue7c1),
            ('\u{F272}', text::symbols::uf272),
            ('\u{F4A5}', text::symbols::uf4a5),
            ('\u{E7BA}', text::symbols::ue7ba),
            ('\u{E897}', text::symbols::ue897),
        ],
    ),
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_symbol_is_listed_once_under_its_own_name() {
        let all: Vec<_> = groups().flat_map(|(_, symbols)| symbols).collect();
        let glyphs: HashSet<_> = all.iter().map(|symbol| symbol.glyph).collect();
        let names: HashSet<_> = all.iter().map(|symbol| symbol.name).collect();
        assert_eq!(
            (glyphs.len(), names.len()),
            (all.len(), all.len()),
            "番号と名前は重ならない"
        );
    }
}
