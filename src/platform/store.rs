//! Microsoft Store から入れたものの更新。
//!
//! 通信は、Windows の Store の仕組みが行う。パッケージの外では使えない。

use std::path::Path;

use raw_window_handle::HasWindowHandle;
use windows::{
    Services::Store::{StoreContext, StorePackageUpdateState},
    Win32::{
        Foundation::HWND,
        System::Recovery::{
            RESTART_NO_CRASH, RESTART_NO_HANG, RESTART_NO_REBOOT, RegisterApplicationRestart,
        },
        UI::Shell::IInitializeWithWindow,
    },
    core::{AgileReference, HSTRING, Interface as _},
};

pub use windows::core::Result;

use super::{autostart, launch, window_hook};

/// 見つかった更新。
///
/// WinRT の一覧と非同期の型は、`windows` クレートからは名前を書けないので、関数に閉じ込める。
pub struct Update(Box<dyn Fn(HWND) -> Result<Installing> + Send>);

/// 確認の画面の、持ち主になるウィンドウ。
#[derive(Clone, Copy)]
pub struct Owner(HWND);

impl Owner {
    pub fn of(window: &impl HasWindowHandle) -> Result<Self> {
        window_hook::handle(window).map(Self)
    }
}

/// 入れ始めた更新。
pub struct Installing(Box<dyn FnOnce() -> Result<StorePackageUpdateState> + Send>);

/// 更新が終わったときの様子。入れ終わると、ふつうはその前に、このプロセスが閉じられる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Installed,
    /// 利用者が、Windows の確認の画面でやめた。
    Canceled,
    /// 中の番号は、`StorePackageUpdateState`。
    Failed(i32),
}

/// 更新を探す。なければ `None`。通信が終わるまで待つので、UI スレッドから呼ばない。
pub fn find() -> Result<Option<Update>> {
    let context = StoreContext::GetDefault()?;
    let packages = context
        .GetAppAndOptionalStorePackageUpdatesAsync()?
        .join()?;
    if packages.Size()? == 0 {
        return Ok(None);
    }
    // 見つけたスレッドと、入れるスレッドは違う。
    let packages = AgileReference::new(&packages)?;
    Ok(Some(Update(Box::new(move |hwnd| {
        let owned: IInitializeWithWindow = context.cast()?;
        // SAFETY: hwnd は Owner のもの。ウィンドウがもうなければ、エラーが返る。
        unsafe { owned.Initialize(hwnd) }?;
        let operation =
            context.RequestDownloadAndInstallStorePackageUpdatesAsync(&packages.resolve()?)?;
        Ok(Installing(Box::new(move || {
            operation.join()?.OverallState()
        })))
    }))))
}

impl Update {
    /// 入れ始める。Windows が、`owner` の上に確認の画面を出す。UI スレッドから呼ぶ。
    ///
    /// 答えを待つ間もメッセージを処理するので、GPUI を借用したまま呼ばない。描く処理が割り込んで失敗する。
    pub fn install(&self, owner: Owner) -> Result<Installing> {
        (self.0)(owner.0)
    }
}

impl Installing {
    /// 終わるまで待つので、UI スレッドから呼ばない。
    pub fn wait(self) -> Result<Outcome> {
        Ok(match (self.0)()? {
            StorePackageUpdateState::Completed => Outcome::Installed,
            StorePackageUpdateState::Canceled => Outcome::Canceled,
            StorePackageUpdateState(state) => Outcome::Failed(state),
        })
    }
}

/// 更新のために閉じられたら、終わったあとに起動し直すよう、Windows に頼む。
///
/// `config` は、今使っている設定ファイル。起動し直しても、同じものを使う。
///
/// Windows は、起動してから 60 秒たっていないものは起動し直さない。
pub fn restart_after_update(config: &Path) -> Result<()> {
    let arguments = HSTRING::from(restart_arguments(config));
    let only_updates = RESTART_NO_CRASH | RESTART_NO_HANG | RESTART_NO_REBOOT;
    // SAFETY: arguments は NUL で終わり、写しが取られるまで生きている。
    unsafe { RegisterApplicationRestart(&arguments, only_updates) }
}

fn restart_arguments(config: &Path) -> String {
    let config = config.to_string_lossy();
    // 利用者が起動したことにすると、出すモニターがないときに設定画面が開く。
    launch::command_line(&[autostart::FLAG, "--config", &config].map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_settings_are_used_after_the_restart() {
        let config = r"C:\My Settings\config.toml";
        let arguments = launch::arguments(&restart_arguments(Path::new(config)));
        assert_eq!(arguments, ["--autostart", "--config", config]);
    }
}
