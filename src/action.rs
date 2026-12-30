//! タイルを押したときのアクション。失敗したら、詳しい理由をログに書き、タイルに出す短い文を返す。

use std::time::Duration;

use async_channel::Sender;
use gpui::{App, AppContext as _, Task};

use crate::{
    app::AppEvent,
    config::KeyChord,
    platform::{
        input, launch,
        media::{MediaCommand, Remote},
    },
    text,
};

/// 起動してから、開いたものが前面に出るまで待つ時間。
const SETTLE_TIME: Duration = Duration::from_secs(1);

/// 起動先が応答するまで戻らないことがあるので、バックグラウンドで起動する。
///
/// 起動できたら、`SETTLE_TIME` のあとで `LaunchSettled` を送る。
pub fn launch(
    path: String,
    args: Vec<String>,
    events: Sender<AppEvent>,
    cx: &App,
) -> Task<Result<(), &'static str>> {
    let executor = cx.background_executor().clone();
    cx.background_spawn(async move {
        launch::launch(&path, &args).map_err(|error| {
            log::warn!("{path} を起動できません: {error}");
            text::action::launch_failed()
        })?;
        executor.timer(SETTLE_TIME).await;
        // 受け手がなくなるのは、終了するときだけ。
        let _ = events.try_send(AppEvent::LaunchSettled);
        Ok(())
    })
}

/// 再生中のアプリが応答しないと 10 秒ほど戻らないので、バックグラウンドで送る。
pub fn control(remote: Remote, command: MediaCommand, cx: &App) -> Task<Result<(), &'static str>> {
    cx.background_spawn(async move {
        remote
            .send(command)
            .inspect(|()| log::debug!("再生中のアプリに {command:?} を送りました"))
            .map_err(|error| {
                log::warn!("再生中のアプリに {command:?} を送れません: {error}");
                text::action::control_failed()
            })
    })
}

/// 再生中の曲を、`position` へ移す。`control` と同じく、バックグラウンドで送る。
pub fn seek(remote: Remote, position: Duration, cx: &App) -> Task<Result<(), &'static str>> {
    cx.background_spawn(async move {
        remote.seek(position).map_err(|error| {
            log::warn!("再生位置を変えられません: {error}");
            text::action::control_failed()
        })
    })
}

/// `chords` を、順に押す。
pub fn press(chords: &[KeyChord]) -> Result<(), &'static str> {
    chords.iter().try_for_each(|chord| {
        input::press(chord).map_err(|error| {
            log::warn!("{chord:?} を送れません: {error}");
            text::action::keys_failed()
        })
    })
}
