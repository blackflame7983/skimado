//! 指の `WM_POINTER*` を読む。
//!
//! GPUI 0.3.0 は指のタッチを受け取らず、OS がマウスに変えたものだけを扱う。それでは、指を離すまで
//! 押したことがわからない。

use gpui::{TouchEvent, TouchId, TouchPhase, point, px};
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    UI::{
        Input::Pointer::GetPointerType,
        WindowsAndMessaging::{
            POINTER_INPUT_TYPE, POINTER_MESSAGE_FLAG_CANCELED, POINTER_MESSAGE_FLAG_PRIMARY,
            PT_TOUCH, WM_NCPOINTERDOWN, WM_NCPOINTERUP, WM_NCPOINTERUPDATE,
            WM_POINTERCAPTURECHANGED, WM_POINTERDOWN, WM_POINTERENTER, WM_POINTERLEAVE,
            WM_POINTERUP, WM_POINTERUPDATE,
        },
    },
};

/// 指の状態が変わった通知。
#[derive(Debug)]
pub struct TouchSample {
    pointer: u32,
    phase: TouchPhase,
    /// ウィンドウの左上からの位置。物理ピクセル。中断では意味を持たない。
    position: (i32, i32),
    /// ほかに触れている指がないときに触れた指。
    pub primary: bool,
}

impl TouchSample {
    /// `scale` は、論理ピクセル1つあたりの物理ピクセル。
    pub fn to_event(&self, scale: f32) -> TouchEvent {
        let (x, y) = self.position;
        TouchEvent {
            id: TouchId(self.pointer.into()),
            phase: self.phase,
            position: point(px(x as f32 / scale), px(y as f32 / scale)),
            ..Default::default()
        }
    }
}

/// 指から届いた `WM_POINTER*` か。ペンとタッチパッドは含まない。
///
/// 一部だけを `DefWindowProc` に渡すと動作が未定義になるので、使わない通知も含める。
pub(super) fn is_touch(message: u32, wparam: WPARAM) -> bool {
    if !matches!(
        message,
        WM_NCPOINTERUPDATE
            | WM_NCPOINTERDOWN
            | WM_NCPOINTERUP
            | WM_POINTERUPDATE
            | WM_POINTERDOWN
            | WM_POINTERUP
            | WM_POINTERENTER
            | WM_POINTERLEAVE
            | WM_POINTERCAPTURECHANGED
    ) {
        return false;
    }
    let mut kind = POINTER_INPUT_TYPE::default();
    // SAFETY: 書き込み先はローカル変数。知らない番号ならエラーが返る。
    unsafe { GetPointerType(pointer(wparam), &mut kind) }.is_ok() && kind == PT_TOUCH
}

/// `is_touch` が真になった通知を読む。指の状態が変わらない通知なら `None`。
pub(super) fn read(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<TouchSample> {
    let has = |flag: u32| (wparam.0 >> 16) as u32 & flag != 0;
    let phase = match message {
        WM_POINTERCAPTURECHANGED => TouchPhase::Cancelled,
        _ if has(POINTER_MESSAGE_FLAG_CANCELED) => TouchPhase::Cancelled,
        WM_POINTERDOWN | WM_NCPOINTERDOWN => TouchPhase::Started,
        WM_POINTERUPDATE | WM_NCPOINTERUPDATE => TouchPhase::Moved,
        WM_POINTERUP | WM_NCPOINTERUP => TouchPhase::Ended,
        _ => return None,
    };
    Some(TouchSample {
        pointer: pointer(wparam),
        phase,
        position: client_position(hwnd, lparam),
        primary: has(POINTER_MESSAGE_FLAG_PRIMARY),
    })
}

/// 指の番号。
pub(super) fn pointer(wparam: WPARAM) -> u32 {
    wparam.0 as u16 as u32
}

/// 通知の位置。タイトルバーと枠を除いた所の左上から数えた、物理ピクセル。
pub(super) fn client_position(hwnd: HWND, lparam: LPARAM) -> (i32, i32) {
    let mut position = POINT {
        x: (lparam.0 as i16).into(),
        y: ((lparam.0 >> 16) as i16).into(),
    };
    // SAFETY: 書き込み先はローカル変数。hwnd は、今メッセージを受け取っている自分のウィンドウ。
    let _ = unsafe { ScreenToClient(hwnd, &mut position) };
    (position.x, position.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 画面の (-22, 2465) に届いた通知を読む。ウィンドウがないので、座標は画面のまま。
    fn read_at(message: u32, flags: u32) -> Option<TouchSample> {
        let wparam = WPARAM((flags << 16 | 7) as usize);
        let lparam = LPARAM(2465 << 16 | (-22_i16) as u16 as isize);
        read(HWND::default(), message, wparam, lparam)
    }

    fn phase(message: u32, flags: u32) -> Option<TouchPhase> {
        read_at(message, flags).map(|sample| sample.phase)
    }

    #[test]
    fn position_becomes_logical_pixels() {
        let touch = read_at(WM_POINTERDOWN, 0).unwrap().to_event(1.0);
        assert_eq!(touch.position, point(px(-22.), px(2465.)));
        let touch = read_at(WM_POINTERDOWN, 0).unwrap().to_event(2.0);
        assert_eq!(touch.position, point(px(-11.), px(1232.5)));
    }

    #[test]
    fn interrupted_touch_is_cancelled() {
        assert_eq!(phase(WM_POINTERUP, 0), Some(TouchPhase::Ended));
        assert_eq!(
            phase(WM_POINTERUP, POINTER_MESSAGE_FLAG_CANCELED),
            Some(TouchPhase::Cancelled)
        );
        assert_eq!(
            phase(WM_POINTERCAPTURECHANGED, 0),
            Some(TouchPhase::Cancelled)
        );
    }

    #[test]
    fn only_the_first_finger_is_primary() {
        let down = |flags| read_at(WM_POINTERDOWN, flags).unwrap().primary;
        assert!(down(POINTER_MESSAGE_FLAG_PRIMARY));
        assert!(!down(0));
    }
}
