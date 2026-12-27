//! パッケージの中から使う、Windows の「スタートアップ アプリ」。
//!
//! パッケージの中からレジストリの `Run` に書いても、Windows には届かない。

use windows::{
    ApplicationModel::{Activation::ActivationKind, AppInstance, StartupTask, StartupTaskState},
    core::{Result, h},
};

use super::Refused;

/// `packaging/AppxManifest.xml` の `TaskId`。
fn task() -> Result<StartupTask> {
    StartupTask::GetAsync(h!("Skimado"))?.join()
}

/// 理由がわからなければ、利用者が起動したとみなす。
pub fn started_this() -> bool {
    AppInstance::GetActivatedEventArgs()
        .and_then(|start| start.Kind())
        .is_ok_and(|kind| kind == ActivationKind::StartupTask)
}

pub fn is_enabled() -> bool {
    match task().and_then(|task| task.State()) {
        Ok(state) => is_on(state),
        Err(error) => {
            log::warn!("自動起動の状態を読めません: {error}");
            false
        }
    }
}

pub fn set(enabled: bool) -> std::result::Result<(), Refused> {
    let task = task()?;
    let state = if enabled {
        task.RequestEnableAsync()?.join()?
    } else {
        task.Disable()?;
        task.State()?
    };
    check(state, enabled)
}

/// 頼んだあとの `state` が、頼んだとおりか。
fn check(state: StartupTaskState, enabled: bool) -> std::result::Result<(), Refused> {
    match state {
        _ if is_on(state) == enabled => Ok(()),
        StartupTaskState::DisabledByUser => Err(Refused::ByUser),
        _ => Err(Refused::ByPolicy),
    }
}

fn is_on(state: StartupTaskState) -> bool {
    matches!(
        state,
        StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy
    )
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::platform::{com::Apartment, package};

    #[test]
    fn what_the_user_or_the_policy_decided_is_not_overridden() {
        use StartupTaskState as State;
        assert!(check(State::Enabled, true).is_ok());
        assert!(check(State::DisabledByUser, false).is_ok());
        let refused = |state, enabled| check(state, enabled).unwrap_err();
        assert!(matches!(
            refused(State::DisabledByUser, true),
            Refused::ByUser
        ));
        assert!(matches!(
            refused(State::DisabledByPolicy, true),
            Refused::ByPolicy
        ));
        assert!(matches!(
            refused(State::EnabledByPolicy, false),
            Refused::ByPolicy
        ));
    }

    /// 設定画面と同じく、STA のスレッドから呼ぶ。
    #[test]
    #[ignore = "パッケージの中で動かす。自動起動を切り替える"]
    fn turns_on_and_off() {
        assert!(package::family().is_some(), "パッケージの外で動いている");
        let _com = Apartment::enter().unwrap();
        let before = is_enabled();
        for enabled in [true, false, before] {
            let start = Instant::now();
            set(enabled).unwrap();
            assert_eq!(is_enabled(), enabled);
            println!("{enabled}: {:?}", start.elapsed());
        }
    }
}
