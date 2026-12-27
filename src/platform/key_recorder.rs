//! ホットキーや、ボタンが送るキーを決めるために、次に押されたキーを読む。

use std::cell::RefCell;

use windows::{
    Win32::{
        Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM},
        System::Threading::GetCurrentThreadId,
        UI::{
            Input::KeyboardAndMouse::{
                GetKeyState, MAPVK_VSC_TO_VK, MapVirtualKeyW, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE,
                VK_LWIN, VK_MENU, VK_PROCESSKEY, VK_RWIN, VK_SHIFT,
            },
            WindowsAndMessaging::{
                CallNextHookEx, HC_ACTION, HHOOK, MSG, PM_REMOVE, SetWindowsHookExW, WH_GETMESSAGE,
                WM_KEYDOWN, WM_KEYUP, WM_NULL, WM_SYSKEYDOWN, WM_SYSKEYUP,
            },
        },
    },
    core::{Owned, Result},
};

use super::input;
use crate::config::KeyChord;

/// 押されたキー。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    Chord(KeyChord),
    /// 修飾キーのない Esc。
    Escape,
    /// 設定ファイルに書く名前がないキー。
    Unnamed,
}

type OnPress = Box<dyn Fn(Pressed)>;

thread_local! {
    static ON_PRESS: RefCell<Option<OnPress>> = const { RefCell::new(None) };
}

/// このスレッドのウィンドウに届くキーを横取りする。破棄すると、元に戻る。
///
/// GPUI のキーの知らせでは足りない。Shift と数字の組は記号に変わり、音量のキーは届かない。
pub struct KeyRecorder {
    _hook: Owned<HHOOK>,
}

impl KeyRecorder {
    /// 修飾キーのほかが押されるたびに、`on_press` を呼ぶ。メッセージを受け取るスレッドから呼ぶ。
    pub fn start(on_press: impl Fn(Pressed) + 'static) -> Result<Self> {
        // SAFETY: hook_proc は関数なので、ずっと有効。このスレッドだけに付ける。
        let hook = unsafe {
            let thread = GetCurrentThreadId();
            let hook =
                SetWindowsHookExW(WH_GETMESSAGE, Some(hook_proc), None::<HINSTANCE>, thread)?;
            Owned::new(hook)
        };
        ON_PRESS.set(Some(Box::new(on_press)));
        Ok(Self { _hook: hook })
    }
}

/// 中でパニックするとプロセスが止まるので、読んで知らせるだけにする。
unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && wparam.0 as u32 & PM_REMOVE.0 != 0 {
        // SAFETY: HC_ACTION なら、取り出したばかりの MSG を指す。書き換えてもよい。
        let message = unsafe { &mut *(lparam.0 as *mut MSG) };
        let is_down = matches!(message.message, WM_KEYDOWN | WM_SYSKEYDOWN);
        // 押したままのキーは、何度も届く。
        let is_repeated = message.lParam.0 & 1 << 30 != 0;
        if is_down
            && !is_repeated
            && let Some(pressed) = read(key_of(message), is_held)
        {
            ON_PRESS.with_borrow(|on_press| on_press.iter().for_each(|send| send(pressed)));
        }
        if is_down || matches!(message.message, WM_KEYUP | WM_SYSKEYUP) {
            message.message = WM_NULL;
        }
    }
    // SAFETY: 受け取った引数を、そのまま次へ渡す。最初の引数は使われない。
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// 押されたキー。日本語入力が先に受け取ったキーも、もとのキーに戻す。
fn key_of(message: &MSG) -> VIRTUAL_KEY {
    let key = VIRTUAL_KEY(message.wParam.0 as u16);
    if key != VK_PROCESSKEY {
        return key;
    }
    let scan_code = (message.lParam.0 >> 16) as u8;
    // SAFETY: 値を渡して値を受け取るだけ。
    VIRTUAL_KEY(unsafe { MapVirtualKeyW(scan_code.into(), MAPVK_VSC_TO_VK) } as u16)
}

fn is_held(key: VIRTUAL_KEY) -> bool {
    // SAFETY: 値を渡して値を受け取るだけ。
    unsafe { GetKeyState(key.0.into()) < 0 }
}

/// `key` を押したときの知らせ。修飾キーだけなら、次のキーを待つので `None`。
fn read(key: VIRTUAL_KEY, is_held: impl Fn(VIRTUAL_KEY) -> bool) -> Option<Pressed> {
    if [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN].contains(&key) {
        return None;
    }
    let chord = input::key(key).map(|named| KeyChord {
        ctrl: is_held(VK_CONTROL),
        shift: is_held(VK_SHIFT),
        alt: is_held(VK_MENU),
        win: is_held(VK_LWIN) || is_held(VK_RWIN),
        key: named,
    });
    Some(match chord {
        None => Pressed::Unnamed,
        Some(chord) if key == VK_ESCAPE && !chord.has_modifier() => Pressed::Escape,
        Some(chord) => Pressed::Chord(chord),
    })
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_1, VK_D, VK_F7, VK_NUMPAD1, VK_OEM_3, VK_VOLUME_UP,
    };

    use super::*;

    #[test]
    fn combination_is_read_with_every_modifier_held() {
        for (key, held, expected) in [
            (VK_D, &[VK_CONTROL, VK_MENU][..], "Ctrl+Alt+D"),
            (VK_1, &[VK_CONTROL, VK_SHIFT], "Ctrl+Shift+1"),
            (VK_VOLUME_UP, &[VK_RWIN], "Win+VolumeUp"),
            (VK_ESCAPE, &[VK_CONTROL], "Ctrl+Esc"),
            (VK_F7, &[], "F7"),
        ] {
            let pressed = read(key, |modifier| held.contains(&modifier));
            assert_eq!(pressed, Some(Pressed::Chord(expected.parse().unwrap())));
        }
    }

    #[test]
    fn keys_that_cannot_be_a_hotkey_are_told_apart() {
        for modifier in [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN] {
            assert_eq!(read(modifier, |key| key == modifier), None);
        }
        assert_eq!(read(VK_ESCAPE, |_| false), Some(Pressed::Escape));
        for key in [VK_NUMPAD1, VK_OEM_3] {
            assert_eq!(read(key, |_| false), Some(Pressed::Unnamed));
        }
    }
}
