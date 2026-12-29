//! 1行の文字を書く欄。書いた文字は、Enter を押すか、欄を離れたときに、まとめて設定に書く。

use gpui::{
    App, AppContext as _, Context, Div, Entity, Focusable as _, SharedString, Subscription, Window,
};
use gpui_kit::component::input::{InputEvent, InputState, SelectAll};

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
    refused: Option<Refused>,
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

/// 設定に書けなかった文字。直すか、相手が変わるまで、欄に残す。
struct Refused {
    /// 欄に入っていた文字。
    shown: SharedString,
    reason: SharedString,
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
            refused: None,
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
        self.refused = None;
    }

    /// 書いた文字を、設定に書いた。
    pub fn accept(&mut self, window: &mut Window, cx: &mut Context<Settings>) {
        self.fill(window, cx);
    }

    /// 書いた文字を、設定に書けなかった。直せるように、`reason` と一緒に欄に残す。
    ///
    /// `reason` がないのは、設定ファイルのほうに誤りがあるとき。
    pub fn refuse(
        &mut self,
        reason: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Settings>,
    ) {
        match reason {
            Some(reason) => {
                let shown = self.input.read(cx).value();
                self.refused = Some(Refused { shown, reason });
            }
            None if !self.is_focused(window, cx) => self.fill(window, cx),
            None => {}
        }
    }

    /// 欄に残っている文字を、書けなかった理由。直し始めたら `None`。
    pub fn refusal(&self, cx: &App) -> Option<SharedString> {
        let refused = self.refused.as_ref()?;
        (refused.shown == self.input.read(cx).value()).then(|| refused.reason.clone())
    }

    /// 欄にいれば、書きかけの文字を捨てて、設定の値に戻す。
    pub fn restore(&mut self, window: &mut Window, cx: &mut Context<Settings>) {
        if self.is_focused(window, cx) {
            self.fill(window, cx);
        }
    }

    /// 書き換えた文字と、その相手と、前の値。
    ///
    /// 断った文字は、欄に戻るまで、もう書こうとしない。ほかの操作まで断ってしまうため。
    pub fn written(&self, window: &Window, cx: &App) -> Option<(O, String, String)> {
        if self.refusal(cx).is_some() && !self.is_focused(window, cx) {
            return None;
        }
        let Original { owner, text, shown } = self.of.as_ref()?;
        let value = self.input.read(cx).value();
        let written = value.trim();
        (value != *shown && written != text)
            .then(|| (owner.clone(), text.clone(), written.to_owned()))
    }

    /// 欄に入り、文字を全部選ぶ。
    pub fn enter(&self, window: &mut Window, cx: &mut Context<Settings>) {
        self.input.focus_handle(cx).focus(window, cx);
        // 欄を描いてからでないと、届かない。
        window.on_next_frame(|window, cx| window.dispatch_action(Box::new(SelectAll), cx));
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
