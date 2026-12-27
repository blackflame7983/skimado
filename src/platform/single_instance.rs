//! 二重起動を防ぐ。ドックの帯が2本積まれたり、設定画面が2つ開いたりしないようにする。

use windows::{
    Win32::{
        Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::{CreateMutexW, WaitForSingleObject},
    },
    core::{Error, PCWSTR, Result, w},
};

pub const DOCK: PCWSTR = w!("Skimado.SingleInstance");
pub const SETTINGS: PCWSTR = w!("Skimado.Settings");

/// `name` のプロセスが、ほかに動いていなければ `true`。`true` の間は、ほかでは `false` になる。
///
/// `name` は、このモジュールの定数のどちらか。
///
/// 所有者はスレッドなので、プロセスが終わるまで続くメインスレッドから呼ぶ。
pub fn acquire(name: PCWSTR) -> Result<bool> {
    // SAFETY: 名前は NUL で終わる定数。ハンドルは閉じず、プロセスの終了時に OS に任せる。
    let mutex = unsafe { CreateMutexW(None, false, name) }?;
    // SAFETY: mutex は開いたばかりで、閉じることはない。
    match unsafe { WaitForSingleObject(mutex, 0) } {
        // 強制終了された前の持ち主から引き継ぐと、WAIT_ABANDONED になる。
        WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        _ => Err(Error::from_thread()),
    }
}
