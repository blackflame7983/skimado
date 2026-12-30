//! ほかのアプリを使っている間も届く、ホットキー。

use windows::{
    Win32::{
        Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, HWND},
        UI::Input::KeyboardAndMouse::{
            MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
            UnregisterHotKey,
        },
    },
    core,
};

use super::{input, window_hook::DockWindow};
use crate::config::KeyChord;

/// `WM_HOTKEY` の `wparam`。
pub(super) const DASHBOARD: i32 = 1;

/// ダッシュボードを開くか閉じるホットキー。破棄すると、ほかのアプリが使えるようになる。
///
/// 登録し直すときは、先に破棄する。同じ番号で登録しても、前の組み合わせは残る。
pub struct Hotkey(HWND);

impl Hotkey {
    /// UI スレッドから呼ぶ。失敗したときの `Err` は、利用者に見せる文。
    pub fn register(window: &DockWindow, chord: &KeyChord) -> Result<Self, String> {
        register(window.0, chord).map_err(|error| {
            let reason = if error.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() {
                "ほかのアプリか Windows が使っています".into()
            } else {
                error.message()
            };
            format!(
                "ショートカットキー「{chord}」を使えません: {reason}。[hotkeys] の dashboard を\
                 別の組み合わせに変えて、保存してください"
            )
        })?;
        Ok(Self(window.0))
    }
}

impl Drop for Hotkey {
    fn drop(&mut self) {
        // SAFETY: ポインターを渡さない。失敗するのは、ウィンドウがもうないときだけ。
        let _ = unsafe { UnregisterHotKey(Some(self.0), DASHBOARD) };
    }
}

fn register(window: HWND, chord: &KeyChord) -> core::Result<()> {
    let modifiers = [
        (chord.ctrl, MOD_CONTROL),
        (chord.shift, MOD_SHIFT),
        (chord.alt, MOD_ALT),
        (chord.win, MOD_WIN),
    ]
    .into_iter()
    .filter_map(|(pressed, modifier)| pressed.then_some(modifier))
    // 押し続けても、開閉を繰り返さない。
    .fold(MOD_NOREPEAT, |all, modifier| all | modifier);
    let key = input::virtual_key(chord.key).0.into();
    // SAFETY: ポインターを渡さない。別のスレッドのウィンドウなら、エラーが返る。
    unsafe { RegisterHotKey(Some(window), DASHBOARD, modifiers, key) }
}
