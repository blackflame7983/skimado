//! 1行の文字を書く欄。書いた文字は、Enter を押すか、欄を離れたときに、まとめて設定に書く。

use gpui::{
    App, AppContext as _, Context, Div, Entity, Focusable as _, SharedString, Subscription, Window,
};
use gpui_kit::component::input::{InputEvent, InputState};

use super::{parts, view::Settings};
use crate::config::Board;

/// 書いた文字を付ける相手。見ているものが先に変わっても、別のものに付けない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub board: Board,
    /// ページの名前。
    pub page: String,
    pub tile: Option<usize>,
}

/// `O` は、書いた文字を付ける相手。ボタンやページなら `Owner`。
pub struct Entry<O = Owner> {
    input: Entity<InputState>,
    of: Option<Original<O>>,
    _subscription: Subscription,
}

/// 書き換える前の文字。
struct Original<O> {
    owner: O,
    /// 設定の値。
    text: String,
    /// 欄に入れた文字。改行を含む値は、1行に直される。
    shown: SharedString,
}

impl<O: Clone + PartialEq> Entry<O> {
    pub fn new(placeholder: &'static str, window: &mut Window, cx: &mut Context<Settings>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscription = cx.subscribe_in(&input, window, |settings, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                settings.commit(window, cx);
            }
        });
        Self {
            input,
            of: None,
            _subscription: subscription,
        }
    }

    /// 欄を、`owner` の値に合わせる。`None` なら、空にする。
    pub fn follow(
        &mut self,
        of: Option<(O, String)>,
        window: &mut Window,
        cx: &mut Context<Settings>,
    ) {
        let is_writing = self.is_writing(window, cx);
        if let (Some(old), Some((owner, text))) = (&mut self.of, &of)
            && old.owner == *owner
            // 書いている途中の文字を、上書きしない。
            && (old.text == *text || is_writing)
        {
            old.text.clone_from(text);
            return;
        }
        self.of = of.map(|(owner, text)| Original {
            owner,
            text,
            shown: SharedString::default(),
        });
        self.fill(window, cx);
    }

    fn fill(&mut self, window: &mut Window, cx: &mut Context<Settings>) {
        let text = self.of.as_ref().map_or("", |of| &of.text).to_owned();
        if self.input.read(cx).value() != text {
            self.input
                .update(cx, |input, cx| input.set_value(text, window, cx));
        }
        if let Some(of) = &mut self.of {
            of.shown = self.input.read(cx).value();
        }
    }

    /// 書いた文字を、設定に書いたか、書けなかった。欄に残して直させるのは、まだ欄にいるときだけ。
    pub fn settle(&mut self, is_written: bool, window: &mut Window, cx: &mut Context<Settings>) {
        if is_written || !self.is_focused(window, cx) {
            self.fill(window, cx);
        }
    }

    /// 書き換えた文字と、その相手と、前の値。
    pub fn written(&self, cx: &App) -> Option<(O, String, String)> {
        let Original { owner, text, shown } = self.of.as_ref()?;
        let value = self.input.read(cx).value();
        let written = value.trim();
        (value != *shown && written != text)
            .then(|| (owner.clone(), text.clone(), written.to_owned()))
    }

    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.input.focus_handle(cx).is_focused(window)
    }

    fn is_writing(&self, window: &Window, cx: &App) -> bool {
        let input = self.input.read(cx);
        let shown = self.of.as_ref().map(|of| &of.shown);
        self.is_focused(window, cx) && (input.is_composing() || Some(&input.value()) != shown)
    }

    /// `label` は、画面を読み上げるときの名前。
    pub fn draw(&self, label: &'static str, window: &Window, cx: &App) -> Div {
        parts::text_field(&self.input, label, window, cx)
    }
}
