//! 設定ファイルを1か所だけ書き換える。利用者の書いたコメントと並びは、そのまま残す。

use crate::text::{self, Language};

use std::mem;

use toml_edit::{Array, InlineTable, Item, Table, TableLike, Value};

use super::{
    Animation, CalendarEdit, ConfigError, Edge, FontName, Grid, IconStyle, KeyChord, Look,
    Material, MonitorSelector, PageChange, Paint, Plugin, Rgb,
    document::{Step, edit, missing, number, remove, set, tables},
};

/// 表を書き足すときの並び。`example.toml` と同じ。
const SECTIONS: [&str; 6] = ["monitor", "dock", "hotkeys", "swipe", "look", "plugins"];

/// 設定の1つの値を変える先か、ページの書き換え。
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// `None` なら、項目を消す。
    Language(Option<Language>),
    Monitor(MonitorSelector),
    Edge(Edge),
    Thickness(u32),
    SwipePages(bool),
    SwipeDashboard(bool),
    /// ホイールで、ページを変えるか。
    Wheel(bool),
    Animation(Animation),
    /// `None` なら、項目を消す。
    Hotkey(Option<KeyChord>),
    /// 棒の動きのほかの、見た目の全部。テーマを選んだとき。
    Look(Look),
    /// `None` なら、項目を消す。
    Color(Paint, Option<Rgb>),
    /// `None` なら、項目を消す。
    Font(Option<FontName>),
    Icons(IconStyle),
    Material(Material),
    Radius(u32),
    Gap(u32),
    Smooth(bool),
    /// 追加機能を、オンかオフにする。
    Plugin(Plugin, bool),
    /// AI からの変更を、受けるか受けないかにする。
    Assistant(bool),
    Page(PageChange),
    Calendar(CalendarEdit),
    /// 順に当てる。1回で元に戻せる。
    All(Vec<Change>),
}

impl Change {
    /// 設定ファイルの中身 `text` に、この変更を当てる。値の正しさは確かめない。
    pub fn apply(&self, text: &str) -> Result<String, ConfigError> {
        // toml_edit は、BOM を捨てる。
        let (bom, body) = match text.strip_prefix('\u{feff}') {
            Some(body) => ("\u{feff}", body),
            None => ("", text),
        };
        Ok([bom, &self.edit(body)?].concat())
    }

    /// `body` は、BOM を除いた中身。
    fn edit(&self, body: &str) -> Result<String, ConfigError> {
        // 書き換える表と項目と、新しい値。表の名前が空なら、どの表の中でもない、始まりの所。
        let (section, key, value) = match self {
            Self::Page(change) => return change.apply(body),
            Self::Calendar(edit) => return edit.apply(body),
            Self::All(changes) => {
                let mut changes = changes.iter();
                return changes.try_fold(body.to_owned(), |body, change| change.edit(&body));
            }
            Self::Language(language) => (
                "",
                "language",
                language.map(|language| language.key().into()),
            ),
            Self::Monitor(MonitorSelector::Auto) => ("monitor", "select", Some("auto".into())),
            Self::Monitor(MonitorSelector::Primary) => {
                ("monitor", "select", Some("primary".into()))
            }
            Self::Monitor(MonitorSelector::Name(name)) => {
                let select = InlineTable::from_iter([("name", name)]);
                ("monitor", "select", Some(select.into()))
            }
            Self::Edge(edge) => {
                let name = match edge {
                    Edge::Bottom => "bottom",
                    Edge::Top => "top",
                    Edge::Left => "left",
                    Edge::Right => "right",
                };
                ("dock", "edge", Some(name.into()))
            }
            Self::Thickness(thickness) => ("dock", "thickness", Some(number(*thickness))),
            Self::SwipePages(on) => ("swipe", "pages", Some((*on).into())),
            Self::SwipeDashboard(on) => ("swipe", "dashboard", Some((*on).into())),
            Self::Wheel(on) => ("swipe", "wheel", Some((*on).into())),
            Self::Animation(animation) => {
                let name = match animation {
                    Animation::Slide => "slide",
                    Animation::Bounce => "bounce",
                    Animation::None => "none",
                };
                ("dashboard", "animation", Some(name.into()))
            }
            Self::Hotkey(chord) => (
                "hotkeys",
                "dashboard",
                chord.map(|chord| chord.to_string().into()),
            ),
            Self::Look(look) => {
                let colors = write(body, "look", "colors", look.colors.key())?;
                let paints = Paint::ALL.map(|paint| Self::Color(paint, look.paint(paint)));
                let shape = [
                    Self::Font(look.font),
                    Self::Icons(look.icons),
                    Self::Material(look.material),
                    Self::Radius(look.radius),
                    Self::Gap(look.gap),
                ];
                let mut rest = paints.iter().chain(&shape);
                return rest.try_fold(colors, |body, change| change.edit(&body));
            }
            Self::Color(paint, color) => (
                "look",
                paint.key(),
                color.map(|color| color.to_string().into()),
            ),
            Self::Font(font) => ("look", "font", font.map(|font| font.0.into())),
            Self::Icons(style) => ("look", "icons", Some(style.key().into())),
            Self::Material(material) => ("look", "material", Some(material.key().into())),
            Self::Radius(radius) => ("look", "radius", Some(number(*radius))),
            Self::Gap(gap) => ("look", "gap", Some(number(*gap))),
            Self::Smooth(on) => ("look", "smooth", Some((*on).into())),
            Self::Plugin(plugin, on) => ("plugins", plugin.key(), Some((*on).into())),
            Self::Assistant(on) => ("plugins", "assistant", Some((*on).into())),
        };
        let Some(value) = value else {
            let path = [Step::Key(section)];
            return remove(body, if section.is_empty() { &[] } else { &path }, key);
        };
        edit(body, |root| {
            let root = root.as_table_mut().ok_or_else(missing)?;
            if let Self::Edge(edge) = self
                && edge.is_vertical() != is_vertical(root)
            {
                turn(root)?;
            }
            match section {
                "" => set(root, key, value),
                section => set(table(root, section)?, key, value),
            }
            Ok(())
        })
    }
}

/// `[section]` の `key` を `value` にする。
fn write(
    body: &str,
    section: &str,
    key: &str,
    value: impl Into<Value>,
) -> Result<String, ConfigError> {
    edit(body, |root| {
        let root = root.as_table_mut().ok_or_else(missing)?;
        set(table(root, section)?, key, value);
        Ok(())
    })
}

/// `[name]` の表。なければ、`SECTIONS` の並びに合う所に作る。
fn table<'a>(root: &'a mut Table, name: &str) -> Result<&'a mut dyn TableLike, ConfigError> {
    if !root.contains_key(name) {
        let position = SECTIONS
            .iter()
            .take_while(|&&section| section != name)
            .filter_map(|section| root.get(section)?.as_table()?.position())
            .max();
        let mut table = Table::new();
        // 同じ位置なら、あとから足した表が後ろに並ぶ。0 は、最初の表より前。
        table.set_position(Some(position.unwrap_or(0)));
        table.decor_mut().set_prefix("\n");
        root.insert(name, table.into());
    }
    root.get_mut(name)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| ConfigError::new(text::config::not_table(name)))
}

/// ドックが、左右の辺に付いているか。
fn is_vertical(root: &Table) -> bool {
    let edge = || root.get("dock")?.as_table_like()?.get("edge")?.as_str();
    matches!(edge(), Some("left" | "right"))
}

/// ドックのページの、列と行を入れ替える。
///
/// 上下の辺と左右の辺の間で、そのまま付け替えると、厚さの方向に並ぶマスの数が変わる。たいていは、
/// 厚さが足りなくなる。
fn turn(root: &mut Table) -> Result<(), ConfigError> {
    let dock = table(root, "dock")?;
    if let Some(grid) = dock.get_mut("grid").and_then(Item::as_table_like_mut) {
        swap_sides(grid);
    } else {
        let Grid { columns, rows } = Grid::default();
        let turned = [("columns", rows), ("rows", columns)];
        let turned = turned.map(|(side, count)| (side, number(count)));
        dock.insert("grid", Item::Value(InlineTable::from_iter(turned).into()));
    }
    for page in tables(root.get_mut("pages")) {
        if let Some(grid) = page.get_mut("grid").and_then(Item::as_table_like_mut) {
            swap_sides(grid);
        }
        for tile in tables(page.get_mut("tiles")) {
            for key in ["pos", "span"] {
                if let Some(pair) = tile.get_mut(key).and_then(Item::as_array_mut) {
                    swap_pair(pair);
                }
            }
        }
    }
    Ok(())
}

fn swap_sides(grid: &mut dyn TableLike) {
    let side = |key| grid.get(key).and_then(Item::as_value).cloned();
    if let (Some(columns), Some(rows)) = (side("columns"), side("rows")) {
        set(grid, "columns", rows);
        set(grid, "rows", columns);
    }
}

fn swap_pair(pair: &mut Array) {
    let mut values = pair.iter_mut();
    if let (Some(first), Some(second)) = (values.next(), values.next()) {
        mem::swap(first, second);
        // 空白とコメントは、場所に付いたまま残す。
        mem::swap(first.decor_mut(), second.decor_mut());
    }
}

#[cfg(test)]
pub mod tests {
    use std::path::Path;

    use super::*;
    use crate::config::{Colors, Config, EXAMPLE, parse};

    /// 読みにくい所に、コメントと空行のある設定。
    pub const BUSY: &str = "\
# 先頭のコメント

version = 1 # 版


   [dock]   # 帯
# 辺の上
edge='top'#詰めて書いた
\tthickness   =   0x100   # 厚さ

# 続くコメント
  grid = {columns=8,   rows = 2 } # 列と行

[look]
# 色の上
accent = \"#112233\"   # 強調

# 末尾の前
gap = 8

[[pages]]
id = \"main\"
  # タイル
  [[pages.tiles]]
  widget = \"media\"
  pos = [ 1, # 列
          2 ]
  span = [8,1]

[[dashboard.pages]]
id = \"board\"

[[dashboard.pages.tiles]]
widget = \"clock\"
pos = [3, 1]
# 最後のコメント
";

    pub fn read(text: &str) -> Config {
        parse(text, Path::new("")).unwrap_or_else(|error| panic!("{error}\n{text}"))
    }

    pub fn edited(text: &str, change: Change) -> String {
        change.apply(text).unwrap()
    }

    /// `before` と `after` で違う行の組。行の数は同じとする。
    pub fn changed_lines<'a>(before: &'a str, after: &'a str) -> Vec<(&'a str, &'a str)> {
        let (before, after): (Vec<_>, Vec<_>) = (
            before.split_inclusive('\n').collect(),
            after.split_inclusive('\n').collect(),
        );
        assert_eq!(before.len(), after.len());
        before
            .into_iter()
            .zip(after)
            .filter(|(before, after)| before != after)
            .collect()
    }

    /// 書いてある項目を変える変更のすべてと、変わる行。
    fn every_change() -> [(Change, &'static str, &'static str); 16] {
        let name = MonitorSelector::Name("A \"1\"".into());
        [
            (
                Change::Monitor(name),
                "select = \"auto\"                     # タッチ対応のサブモニター。なければ、小さいサブモニター。\"primary\" はメインモニター。名前で選ぶなら { name = \"モニターの名前\" }",
                "select = { name = 'A \"1\"' }                     # タッチ対応のサブモニター。なければ、小さいサブモニター。\"primary\" はメインモニター。名前で選ぶなら { name = \"モニターの名前\" }",
            ),
            (
                Change::Edge(Edge::Top),
                "edge = \"bottom\"                     # bottom / top / left / right",
                "edge = \"top\"                     # bottom / top / left / right",
            ),
            (
                Change::Thickness(300),
                "thickness = 240                     # 画面の端からの厚さ。小さすぎるとエラーになります",
                "thickness = 300                     # 画面の端からの厚さ。小さすぎるとエラーになります",
            ),
            (
                Change::SwipePages(false),
                "pages = true                        # 左右にスワイプして、ページを変える",
                "pages = false                        # 左右にスワイプして、ページを変える",
            ),
            (
                Change::Wheel(false),
                "wheel = true                        # マウスのホイールを回して、ページを変える",
                "wheel = false                        # マウスのホイールを回して、ページを変える",
            ),
            (
                Change::SwipeDashboard(false),
                "dashboard = true                    # ドックから上へスワイプして、ダッシュボードを開く。下へスワイプすると閉じる",
                "dashboard = false                    # ドックから上へスワイプして、ダッシュボードを開く。下へスワイプすると閉じる",
            ),
            (
                Change::Animation(Animation::Bounce),
                "animation = \"slide\"                 # slide（スッと出る）/ bounce（ポインと弾む）/ none（すぐに切り替わる）",
                "animation = \"bounce\"                 # slide（スッと出る）/ bounce（ポインと弾む）/ none（すぐに切り替わる）",
            ),
            (
                Change::Animation(Animation::None),
                "animation = \"slide\"                 # slide（スッと出る）/ bounce（ポインと弾む）/ none（すぐに切り替わる）",
                "animation = \"none\"                 # slide（スッと出る）/ bounce（ポインと弾む）/ none（すぐに切り替わる）",
            ),
            (
                Change::Icons(IconStyle::Plate),
                "icons = \"plain\"                     # ボタンのアイコン。plain（そのまま）/ plate（同じ形の台に載せる）",
                "icons = \"plate\"                     # ボタンのアイコン。plain（そのまま）/ plate（同じ形の台に載せる）",
            ),
            (
                Change::Radius(0),
                "radius = 8                          # 角の丸み。0 から 24 まで。省くと、colors に合う丸み",
                "radius = 0                          # 角の丸み。0 から 24 まで。省くと、colors に合う丸み",
            ),
            (
                Change::Gap(24),
                "gap = 12                            # タイルとタイルの間。4 から 24 まで",
                "gap = 24                            # タイルとタイルの間。4 から 24 まで",
            ),
            (
                Change::Smooth(false),
                "smooth = true                       # CPU などのバーを、なめらかに伸び縮みさせる。false なら、1秒ごとに変わる",
                "smooth = false                       # CPU などのバーを、なめらかに伸び縮みさせる。false なら、1秒ごとに変わる",
            ),
            (
                Change::Plugin(Plugin::AmazonMusic, true),
                "amazon_music = false                # Amazon Music が Windows に渡さない曲名、歌手、ジャケットを、通知から補う",
                "amazon_music = true                # Amazon Music が Windows に渡さない曲名、歌手、ジャケットを、通知から補う",
            ),
            (
                Change::Plugin(Plugin::ClaudeCode, true),
                "claude_code = false                 # この PC で動いている Claude Code の状態を、\"agents\" に出す",
                "claude_code = true                 # この PC で動いている Claude Code の状態を、\"agents\" に出す",
            ),
            (
                Change::Assistant(true),
                "assistant = false                   # つないだ Claude Code や Codex が、タイルの並びとテーマを変えられるようにする",
                "assistant = true                   # つないだ Claude Code や Codex が、タイルの並びとテーマを変えられるようにする",
            ),
            (
                Change::Plugin(Plugin::Orca, true),
                "orca = false                        # Orca の中のエージェントの状態を \"agents\" に、各製品の使用量を \"usage\" に出す",
                "orca = true                        # Orca の中のエージェントの状態を \"agents\" に、各製品の使用量を \"usage\" に出す",
            ),
        ]
    }

    #[test]
    fn only_the_line_of_the_changed_value_changes() {
        for (change, before, after) in every_change() {
            let text = edited(EXAMPLE, change.clone());
            let expected = (format!("{before}\n"), format!("{after}\n"));
            let expected = [(expected.0.as_str(), expected.1.as_str())];
            assert_eq!(changed_lines(EXAMPLE, &text), expected, "{change:?}");
            assert_ne!(read(&text), read(EXAMPLE), "{change:?}");
        }
    }

    /// どの表の中でもないので、最初の表より前に書く。
    #[test]
    fn the_language_is_written_before_the_tables() {
        let chosen = edited(EXAMPLE, Change::Language(Some(Language::English)));
        let version = "version = 1\n";
        let expected = EXAMPLE.replacen(version, "version = 1\nlanguage = \"en\"\n", 1);
        assert_eq!(chosen, expected);
        let japanese = edited(&chosen, Change::Language(Some(Language::Japanese)));
        assert_eq!(japanese, chosen.replacen("\"en\"", "\"ja\"", 1));
        assert_eq!(edited(&chosen, Change::Language(None)), EXAMPLE);
    }

    #[test]
    fn crlf_and_the_bom_stay() {
        let crlf = format!("\u{feff}{}", EXAMPLE.replace('\n', "\r\n"));
        let every = every_change().map(|(change, ..)| change);
        let others = [
            Change::Edge(Edge::Left),
            Change::Hotkey("Ctrl+Alt+D".parse().ok()),
            Change::Hotkey(None),
            Change::Color(Paint::Accent, Some(Rgb(0x2dd4bf))),
            Change::Look(Look::default().preset(Colors::Paper)),
            Change::Look(Look::default().preset(Colors::Night)),
            Change::Material(Material::Soft),
        ];
        for change in every.into_iter().chain(others) {
            let expected = edited(EXAMPLE, change.clone()).replace('\n', "\r\n");
            let text = edited(&crlf, change.clone());
            assert_eq!(text, format!("\u{feff}{expected}"), "{change:?}");
        }
    }

    #[test]
    fn unusual_spacing_and_comments_stay() {
        for (change, before, after) in [
            (
                Change::Edge(Edge::Bottom),
                "edge='top'#詰めて書いた\n",
                "edge=\"bottom\"#詰めて書いた\n",
            ),
            (
                Change::Thickness(300),
                "\tthickness   =   0x100   # 厚さ\n",
                "\tthickness   =   300   # 厚さ\n",
            ),
            (
                Change::Color(Paint::Accent, Some(Rgb(0xabc))),
                "accent = \"#112233\"   # 強調\n",
                "accent = \"#000ABC\"   # 強調\n",
            ),
        ] {
            let text = edited(BUSY, change);
            assert_eq!(changed_lines(BUSY, &text), [(before, after)]);
        }
    }

    #[test]
    fn missing_items_are_added_without_touching_the_rest() {
        for (change, line, after) in [
            (Change::Radius(4), "radius = 4\n", "gap = 8\n"),
            (
                Change::SwipePages(false),
                "\n[swipe]\npages = false\n",
                "  grid = {columns=8,   rows = 2 } # 列と行\n",
            ),
            (
                Change::Plugin(Plugin::AmazonMusic, true),
                "\n[plugins]\namazon_music = true\n",
                "gap = 8\n",
            ),
            (
                Change::Monitor(MonitorSelector::Auto),
                "\n[monitor]\nselect = \"auto\"\n",
                "version = 1 # 版\n",
            ),
            (
                Change::Hotkey("f9".parse().ok()),
                "\n[hotkeys]\ndashboard = \"F9\"\n",
                "  grid = {columns=8,   rows = 2 } # 列と行\n",
            ),
            (
                Change::Animation(Animation::None),
                "\n[dashboard]\nanimation = \"none\"\n",
                "  span = [8,1]\n",
            ),
        ] {
            let expected = BUSY.replace(after, &[after, line].concat());
            let text = edited(BUSY, change);
            assert_eq!(text, expected);
            read(&text);
        }
    }

    #[test]
    fn removed_item_takes_only_its_own_line() {
        let text = edited(BUSY, Change::Color(Paint::Accent, None));
        assert_eq!(text, BUSY.replace("accent = \"#112233\"   # 強調\n", ""));
        assert_eq!(read(&text).look.accent, None);
        assert_eq!(
            edited(&text, Change::Color(Paint::Accent, None)),
            text,
            "もうない"
        );

        let text = "version = 1\nlook = { gap = 8, accent = \"#112233\" } # 見た目";
        let removed = edited(text, Change::Color(Paint::Accent, None));
        assert_eq!(
            removed.trim_end(),
            "version = 1\nlook = { gap = 8} # 見た目"
        );

        let text = "version = 1\n[hotkeys]\n# 上の行\ndashboard = \"F9\"";
        let removed = edited(text, Change::Hotkey(None));
        assert_eq!(removed, "version = 1\n[hotkeys]\n# 上の行\n");
    }

    #[test]
    fn choosing_a_theme_replaces_every_color_at_once() {
        let font = FontName::new("メイリオ");
        let mine = edited(BUSY, Change::Color(Paint::Tile, Some(Rgb(0x010203))));
        let mine = edited(&mine, Change::Font(font));
        let mine = edited(&mine, Change::Icons(IconStyle::Plate));
        for colors in Colors::ALL {
            let look = read(&mine).look.preset(colors);
            let text = edited(&mine, Change::Look(look));
            assert_eq!(read(&text).look, look, "{text}");
            // タイルの間、フォント、アイコンと、ほかの所のコメントは残る。
            assert_eq!(
                (look.gap, look.font, look.icons),
                (8, font, IconStyle::Plate)
            );
            assert!(text.contains("# 色の上") && text.contains("# 続くコメント"));
        }
        // 1行に書いた表でも、[look] がなくても同じ。
        let look = Look {
            background: Some(Rgb(0x111111)),
            font: FontName::new("BIZ UDPゴシック"),
            icons: IconStyle::Plate,
            material: Material::Glass,
            radius: 3,
            ..Look::default().preset(Colors::Forest)
        };
        for text in [
            "version = 1\nlook = { gap = 8, accent = \"#112233\" }\n",
            "version = 1\n",
        ] {
            let page = "[[pages]]\nid = \"main\"\n";
            let text = edited(&format!("{text}{page}"), Change::Look(look));
            assert_eq!(read(&text).look, look, "{text}");
        }
    }

    #[test]
    fn turning_the_dock_swaps_the_columns_and_rows_of_its_pages() {
        for original in [EXAMPLE, BUSY] {
            let before = read(original);
            let turned = edited(original, Change::Edge(Edge::Left));
            let after = read(&turned);
            for index in 0..=before.pages.last() {
                let page = |config: &Config| {
                    let page = config.pages.get(config.pages.id(index));
                    let tiles = page.tiles.iter();
                    let tiles: Vec<_> = tiles
                        .map(|tile| tile.place)
                        .map(|place| (place.column, place.row, place.width, place.height))
                        .collect();
                    ((page.grid.columns, page.grid.rows), tiles)
                };
                let (grid, tiles) = page(&before);
                let swapped = tiles.into_iter().map(|(a, b, c, d)| (b, a, d, c));
                assert_eq!(page(&after), ((grid.1, grid.0), swapped.collect()));
            }
            assert_eq!(after.dashboard, before.dashboard);
            let same_side = edited(&turned, Change::Edge(Edge::Right));
            assert_eq!(changed_lines(&turned, &same_side).len(), 1);
            let back = edited(&same_side, Change::Edge(before.dock.edge));
            assert_eq!(back.replace("=\"top\"", "='top'"), original);
        }
    }

    #[test]
    fn turning_keeps_each_comment_where_it_was() {
        let turned = edited(BUSY, Change::Edge(Edge::Right));
        for line in [
            "  grid = {columns=2,   rows = 8 } # 列と行\n",
            "  pos = [ 2, # 列\n          1 ]\n",
            "  span = [1,8]\n",
        ] {
            assert!(turned.contains(line), "{line}\n{turned}");
        }
    }

    #[test]
    fn omitted_grid_is_written_when_the_dock_turns() {
        let text = "version = 1\n[[pages]]\nid = \"main\"\n";
        let turned = edited(text, Change::Edge(Edge::Left));
        assert_eq!(
            turned,
            "version = 1\n\n[dock]\ngrid = { columns = 2, rows = 12 }\nedge = \"left\"\n\
             [[pages]]\nid = \"main\"\n"
        );
        let back = edited(&turned, Change::Edge(Edge::Bottom));
        assert_eq!(read(&back), read(text));
    }

    #[test]
    fn other_ways_to_write_tables_are_changed_too() {
        let text = "\
version = 1
dock = { edge = \"left\", thickness = 200 }
dashboard.animation = \"slide\"
pages = [{ id = \"main\", tiles = [{ widget = \"media\", pos = [2, 5] }] }]
monitor.select.name = \"A\"
look.gap = 4
[[dashboard.pages]]
id = \"board\"
";
        let grid = "dock = { edge = \"left\", thickness = 200, grid = { columns = 2, rows = 12 } }";
        let text = text.replace("dock = { edge = \"left\", thickness = 200 }", grid);
        for change in [
            Change::Edge(Edge::Top),
            Change::Thickness(300),
            Change::Monitor(MonitorSelector::Auto),
            Change::Monitor(MonitorSelector::Primary),
            Change::Animation(Animation::None),
            Change::Gap(8),
        ] {
            let changed = edited(&text, change.clone());
            assert_ne!(read(&changed), read(&text), "{change:?}\n{changed}");
        }
        let turned = read(&edited(&text, Change::Edge(Edge::Top)));
        let place = turned.pages.get(turned.pages.id(0)).tiles[0].place;
        assert_eq!((place.column, place.row), (5, 2));
    }

    #[test]
    fn file_that_is_not_toml_is_reported() {
        for change in [Change::Gap(8), Change::Color(Paint::Accent, None)] {
            assert!(change.apply("version = ").is_err(), "{change:?}");
        }
    }

    #[test]
    fn changes_made_together_are_applied_in_order() {
        let both = Change::All(vec![Change::Gap(4), Change::Radius(2), Change::Gap(6)]);
        let one_by_one = edited(&edited(BUSY, Change::Radius(2)), Change::Gap(6));
        assert_eq!(edited(BUSY, both), one_by_one);
        assert_eq!(edited(BUSY, Change::All(Vec::new())), BUSY);
    }
}
