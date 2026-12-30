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
    plugin,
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
            note: "「再生中の曲」に、Amazon Music が Windows に渡さない曲名、歌手、ジャケットを補います。",
            needs: "Amazon Music の通知を、オンにしておきます。Amazon Music の画面を使っている間は、\
                    補えないことがあります",
            reads: "Windows の通知と、Amazon Music が通知のために置く画像。通知を読む許可は、\
                    ほかのアプリの分も含みますが、使いません",
            sends: "ありません",
        },
        Plugin::ClaudeCode => About {
            name: "Claude Code",
            note: "動いている会話を「AI エージェント」に出します。使用量は出ません。",
            needs: "「AI エージェント」のタイルを置きます。この PC で動いているものが、どこから始めたものでも出ます",
            reads: "公式のコマンド claude agents の答え。題名、フォルダー、状態だけで、会話は読みません。\
                    ほかに、会話のファイルの更新時刻と、動いているプログラムの名前を見ます",
            sends: "ありません",
        },
        Plugin::Codex => About {
            name: "Codex",
            note: "動いている会話を「AI エージェント」に、使用量を「AI の使用量」に出します。",
            needs: "Codex のコマンドを入れて、サインインしておき、タイルを置きます。アプリ、ターミナル、VS Code の\
                    会話が出ます。許可を待っているときも「作業中」と出ます",
            reads: "公式のコマンド codex app-server の答え。題名（なければ最初の頼み）、フォルダー、状態、\
                    会話を始めたアプリの名前、使用量だけで、続きの会話は読みません",
            sends: "ありません。使用量は、Codex のコマンドが OpenAI に問い合わせます",
        },
        Plugin::Orca => About {
            name: "Orca",
            note: "Orca の中の会話を「AI エージェント」に、Claude や Codex などの使用量を「AI の使用量」に出します。",
            needs: "Orca を動かしておき、タイルを置きます",
            reads: "公式のコマンド orca の答え。題名、作業場所の名前、状態、最後の返答、使用量。返答は\
                    全部を受け取り、入る分だけを出します",
            sends: "ありません。使用量は、Orca が各社から取ってきたものです",
        },
        Plugin::T3Code => About {
            name: "T3 Code",
            note: "T3 Code の会話を「AI エージェント」に、Claude などの使用量を「AI の使用量」に出します。",
            needs: "T3 Code を動かしておき、タイルを置きます。片付けた会話は出ません",
            reads: "この PC の T3 Code の答え。題名、プロジェクトの名前、状態、使用量。読み取りだけの鍵を\
                    「Skimado」の名前で作り、使い終わると削除します",
            sends: "ありません",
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
            .child(title("追加機能"))
            .child(small("必要なものだけをオンにします。オフのものは起動しません。").mb(px(12.)))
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
                .map(|&kind| format!("「{}」", items::about(kind).name));
            let names = names.collect::<Vec<_>>().join("か");
            let note = format!("「＋ タイル」から{names}を追加すると、ドックに出ます");
            let page = Page::Board(Board::Dock);
            let label = format!("{} を出すタイルが、まだありません", about.name);
            self.guide(label, note, page, window, cx)
        });
        let feature = Feature {
            field: Field::Plugin(plugin),
            name: about.name,
            note: about.note,
            toggle: toggle.into_any_element(),
            facts: vec![
                ("必要なこと", about.needs),
                ("読むもの", about.reads),
                ("外へ送るもの", about.sends),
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
            true => ("閉じる", '\u{E70E}'),
            false => ("詳しく", '\u{E70D}'),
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
