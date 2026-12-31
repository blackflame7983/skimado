//! 「このアプリについて」の、更新の行。Store から入れたときだけ出す。

use std::mem;

use gpui::{AppContext as _, Context, Div, Styled as _, Task, Window, prelude::FluentBuilder as _};

use super::{
    parts::{self, pressable},
    style,
    view::{Field, Settings},
};
use crate::{
    platform::store::{self, Outcome, Owner, Update},
    text,
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// まだ確かめていないか、確かめられなかった。
    #[default]
    Unknown,
    Checking,
    Latest,
    Found,
    Installing,
}

impl State {
    fn is_busy(self) -> bool {
        matches!(self, Self::Checking | Self::Installing)
    }

    fn note(self) -> Option<&'static str> {
        match self {
            Self::Unknown => None,
            Self::Checking => Some(text::about::update_checking()),
            Self::Latest => Some(text::about::update_latest()),
            Self::Found => Some(text::about::update_found()),
            Self::Installing => Some(text::about::update_installing()),
        }
    }

    /// ボタンの文字。
    fn action(self) -> &'static str {
        match self {
            Self::Found | Self::Installing => text::about::update_now(),
            Self::Unknown | Self::Checking | Self::Latest => text::about::update_check(),
        }
    }
}

#[derive(Default)]
pub struct Updates {
    pub state: State,
    /// 最後に見つけた更新。
    found: Option<Update>,
    /// 見つかったら、すぐに入れ始めるか。ドックの「更新」を押したとき。
    is_wanted: bool,
    /// 確かめているか、入れている間の処理。
    work: Option<Task<()>>,
}

impl Settings {
    pub fn update_row(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.updates.as_ref()?.state;
        let (name, action) = (text::about::update(), state.action());
        let face = parts::face("update", action);
        let face = match state {
            State::Found => parts::chosen("update", face),
            _ => face,
        };
        let button = pressable(
            "update",
            // 「更新」のボタンを、「更新 更新」とは読ませない。
            match action == name {
                true => name.to_owned(),
                false => format!("{name} {action}"),
            },
            face.when(state.is_busy(), |face| face.opacity(style::DISABLED)),
            window,
            cx,
        )
        .disabled(state.is_busy())
        .on_click(cx.listener(move |settings, _, window, cx| match state {
            State::Found => settings.update_now(window, cx),
            _ => settings.check_update(window, cx),
        }));
        let note = state.note().map(Into::into);
        Some(parts::row(name, note, self.problem(Field::Update), button))
    }

    /// 更新があるかを確かめる。もう見つかっていれば、何もしない。
    pub fn check_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(updates) = &mut self.updates else {
            return;
        };
        if updates.state.is_busy() || updates.state == State::Found {
            return;
        }
        updates.state = State::Checking;
        let finding = cx.background_spawn(async { store::find() });
        updates.work = Some(cx.spawn_in(window, async move |settings, cx| {
            let found = finding.await;
            // 失敗するのは、画面を閉じたときだけ。
            let _ = settings.update_in(cx, |settings, window, cx| {
                settings.show_found(found, window, cx);
            });
        }));
        self.take_problem(Field::Update);
        cx.notify();
    }

    fn show_found(
        &mut self,
        found: store::Result<Option<Update>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(updates) = &mut self.updates else {
            return;
        };
        let is_wanted = mem::take(&mut updates.is_wanted);
        match found {
            Ok(found) => {
                updates.state = match found {
                    Some(_) => State::Found,
                    None => State::Latest,
                };
                updates.found = found;
                if is_wanted {
                    self.install_update(window, cx);
                }
            }
            Err(error) => {
                log::warn!("更新を確かめられません: {error}");
                updates.state = State::Unknown;
                self.report(Field::Update, text::about::update_uncheckable(), cx);
            }
        }
        cx.notify();
    }

    /// 更新を入れ始める。まだ見つけていなければ、確かめてから入れる。
    pub fn update_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(updates) = &mut self.updates else {
            return;
        };
        match updates.state {
            State::Installing => {}
            State::Found => self.install_update(window, cx),
            State::Unknown | State::Checking | State::Latest => {
                updates.is_wanted = true;
                self.check_update(window, cx);
            }
        }
    }

    fn install_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(updates) = &mut self.updates else {
            return;
        };
        let Some(update) = updates.found.take() else {
            return;
        };
        let owner = Owner::of(window);
        updates.state = State::Installing;
        updates.work = Some(cx.spawn(async move |settings, cx| {
            // ここでは、画面を借用していない。
            let outcome = match owner.and_then(|owner| update.install(owner)) {
                Ok(installing) => cx.background_spawn(async move { installing.wait() }).await,
                Err(error) => Err(error),
            };
            // 失敗するのは、画面を閉じたときだけ。
            let _ = settings.update(cx, |settings, cx| {
                settings.show_outcome(update, outcome, cx);
            });
        }));
        self.take_problem(Field::Update);
        cx.notify();
    }

    fn show_outcome(
        &mut self,
        update: Update,
        outcome: store::Result<Outcome>,
        cx: &mut Context<Self>,
    ) {
        let Some(updates) = &mut self.updates else {
            return;
        };
        if let Ok(Outcome::Installed) = outcome {
            updates.state = State::Latest;
        } else {
            updates.state = State::Found;
            updates.found = Some(update);
        }
        if let Ok(Outcome::Failed(_)) | Err(_) = outcome {
            log::warn!("更新できません: {outcome:?}");
            self.report(Field::Update, text::about::update_failed(), cx);
        }
        cx.notify();
    }
}
