//! 「追加機能」のページ。

use gpui::{
    AnyElement, AppContext as _, Context, Div, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Window, div, px,
};

use super::{
    parts::{self, card, pressable, small, switch, title},
    style,
    view::{Field, Page, Settings},
};
use crate::{
    config::{Board, Change, Plugin},
    plugin, text,
    ui::tile::glyph,
    widgets::{items, source},
};

/// 1つの追加機能の説明。
struct About {
    name: &'static str,
    note: &'static str,
    /// 動かすのに要ること。
    needs: &'static str,
    reads: &'static str,
    sends: &'static str,
}

fn about(plugin: Plugin) -> About {
    match plugin {
        Plugin::AmazonMusic => About {
            name: "Amazon Music",
            note: text::plugins::amazon_shows(),
            needs: text::plugins::amazon_needs(),
            reads: text::plugins::amazon_reads(),
            sends: text::plugins::amazon_sends(),
        },
        Plugin::ClaudeCode => About {
            name: "Claude Code",
            note: text::plugins::claude_shows(),
            needs: text::plugins::claude_needs(),
            reads: text::plugins::claude_reads(),
            sends: text::plugins::claude_sends(),
        },
        Plugin::Codex => About {
            name: "Codex",
            note: text::plugins::codex_shows(),
            needs: text::plugins::codex_needs(),
            reads: text::plugins::codex_reads(),
            sends: text::plugins::codex_sends(),
        },
        Plugin::Orca => About {
            name: "Orca",
            note: text::plugins::orca_shows(),
            needs: text::plugins::orca_needs(),
            reads: text::plugins::orca_reads(),
            sends: text::plugins::orca_sends(),
        },
        Plugin::T3Code => About {
            name: "T3 Code",
            note: text::plugins::t3_shows(),
            needs: text::plugins::t3_needs(),
            reads: text::plugins::t3_reads(),
            sends: text::plugins::t3_sends(),
        },
    }
}

/// 1つの追加機能の行。
pub struct Feature {
    /// 誤りを出す行と、説明を開いているかの見分けに使う。
    pub field: Field,
    pub name: &'static str,
    pub note: &'static str,
    pub toggle: AnyElement,
    /// 開いたときに出す、見出しと説明。
    pub facts: Vec<(&'static str, &'static str)>,
    /// 説明の下に出す行。
    pub more: Vec<Div>,
    /// 説明を閉じていても、行の下に出す案内。
    pub guide: Option<Div>,
}

impl Settings {
    pub fn plugins_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut rows = vec![self.assistant_row(window, cx)];
        for plugin in [
            Plugin::Orca,
            Plugin::T3Code,
            Plugin::ClaudeCode,
            Plugin::Codex,
            Plugin::AmazonMusic,
        ] {
            rows.push(self.plugin_row(plugin, window, cx));
        }
        div()
            .child(title(text::plugins::title()))
            .child(small(text::plugins::intro()).mb(px(12.)))
            .child(card(rows))
    }

    fn plugin_row(&self, plugin: Plugin, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let about = about(plugin);
        let toggle = switch(
            about.name,
            self.config.plugins.contains(&plugin) || self.is_enabling(plugin),
            move |settings, is_on, window, cx| settings.set_plugin(plugin, is_on, window, cx),
            window,
            cx,
        );
        let kinds: Vec<_> = source::shown_in(plugin).collect();
        let is_hidden = self.config.plugins.contains(&plugin)
            && !kinds.is_empty()
            && !source::is_placed(&kinds, &self.config);
        let guide = is_hidden.then(|| {
            let names = kinds
                .iter()
                .map(|&kind| text::plugins::tile(items::about(kind).name));
            let names = names.collect::<Vec<_>>().join(text::plugins::tile_or());
            let note = text::plugins::tile_missing_note(names);
            let page = Page::Board(Board::Dock);
            let label = text::plugins::tile_missing(about.name);
            self.guide(label, note, page, window, cx)
        });
        let feature = Feature {
            field: Field::Plugin(plugin),
            name: about.name,
            note: about.note,
            toggle: toggle.into_any_element(),
            facts: vec![
                (text::plugins::needs(), about.needs),
                (text::plugins::reads(), about.reads),
                (text::plugins::sends(), about.sends),
            ],
            more: Vec::new(),
            guide,
        };
        self.feature_row(feature, window, cx)
    }

    /// `feature` の行と、開いていれば、その説明。
    ///
    /// 全部の説明を並べると、文字ばかりになって、選ぶものを見つけにくい。
    pub fn feature_row(
        &self,
        feature: Feature,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let field = feature.field;
        let is_open = self.explained == Some(field);
        let id = SharedString::from(format!("about-{}", feature.name));
        let (label, mark) = match is_open {
            true => (text::plugins::close(), '\u{E70E}'),
            false => (text::plugins::details(), '\u{E70D}'),
        };
        let face = div()
            .h(px(34.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(style::RADIUS)
            .text_color(style::MUTED)
            .group_hover(id.clone(), |face| face.bg(style::FAINT))
            .child(label)
            .child(glyph(mark, px(10.)));

        let button = pressable(id, format!("{} {label}", feature.name), face, window, cx);
        let explain = parts::unfold(
            button,
            is_open,
            move |settings, _, cx| {
                settings.explained = (settings.explained != Some(field)).then_some(field);
                cx.notify();
            },
            cx,
        );
        let control = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .child(explain)
            .child(feature.toggle);
        let note = Some(feature.note.into());
        let row = parts::row(feature.name, note, self.problem(field), control);
        if !is_open {
            return match feature.guide {
                Some(guide) => parts::opened(row, [guide]),
                None => row,
            };
        }
        let fact = |(label, text): (&'static str, &'static str)| {
            div()
                .flex()
                .gap(px(12.))
                .child(small(label).flex_none().w(px(84.)))
                .child(div().flex_1().min_w_0().child(parts::spoken(text)))
        };
        let facts = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(style::INSET)
            .children(feature.facts.into_iter().map(fact));
        let rest = feature.guide.into_iter().chain([facts]);
        parts::opened(row, rest.chain(feature.more))
    }

    /// オンにするときは、要る許可を先に求める。
    fn set_plugin(
        &mut self,
        plugin: Plugin,
        is_on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 確かめている途中なら、やめる。
        self.enabling.retain(|(held, _)| *held != plugin);
        let (field, change) = (Field::Plugin(plugin), Change::Plugin(plugin, is_on));
        if !is_on {
            self.change(field, change, window, cx);
            return cx.notify();
        }
        // 要ることと、読むものを、オンにした人に見せる。
        self.explained = Some(field);
        // 許可を求める画面が出ることがある。選ぶまで戻らない。
        let checking = cx.background_spawn(async move { plugin::check(plugin) });
        let enabling = cx.spawn_in(window, async move |settings, cx| {
            let checked = checking.await;
            // 失敗するのは、画面を閉じたときだけ。
            let _ = settings.update_in(cx, |settings, window, cx| {
                settings.enabling.retain(|(held, _)| *held != plugin);
                // 許可がなくても、できる分は補う。
                if settings.change(field, change, window, cx)
                    && let Err(problem) = checked
                {
                    settings.report(field, problem, cx);
                }
                cx.notify();
            });
        });
        self.enabling.push((plugin, enabling));
        cx.notify();
    }

    fn is_enabling(&self, plugin: Plugin) -> bool {
        self.enabling.iter().any(|(held, _)| *held == plugin)
    }
}
