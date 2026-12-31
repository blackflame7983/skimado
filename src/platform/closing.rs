//! ウィンドウのないプロセスで、Windows からの「閉じて」を受け取る。
//!
//! 更新するとき、Windows はパッケージのプロセスを全部閉じる。受け取るウィンドウがないと、強制終了まで
//! 40 秒近く待たされ、その間、ドックも出ない。

use std::{sync::mpsc, thread};

use windows::{
    Win32::{
        Foundation::{E_FAIL, HWND, LPARAM, LRESULT, WPARAM},
        UI::{
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::{
                CreateWindowExW, DispatchMessageW, GetMessageW, MSG, WINDOW_EX_STYLE, WM_CLOSE,
                WM_ENDSESSION, WS_POPUP,
            },
        },
    },
    core::{Error, Result, w},
};

type OnClose = Box<dyn Fn()>;

/// 見えないウィンドウを作り、閉じるように頼まれたら、専用のスレッドで `on_close` を呼ぶ。
///
/// ウィンドウは、プロセスが終わるまで残る。
pub fn watch(on_close: impl Fn() + Send + 'static) -> Result<()> {
    start(on_close).map(drop)
}

/// 作ったウィンドウの `HWND` を返す。
fn start(on_close: impl Fn() + Send + 'static) -> Result<isize> {
    let (opened, window) = mpsc::channel();
    thread::Builder::new()
        .name("closing".into())
        .spawn(move || {
            let window = open(Box::new(on_close)).map(|hwnd| hwnd.0 as isize);
            let is_open = window.is_ok();
            // 受け手は下の recv なので、送信は失敗しない。
            let _ = opened.send(window);
            let mut message = MSG::default();
            // SAFETY: 書き込み先はローカル変数。失敗なら -1 が返る。
            while is_open && unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
                // SAFETY: message は GetMessageW が書いたもの。
                unsafe { DispatchMessageW(&message) };
            }
        })?;
    window.recv().map_err(|_| Error::from(E_FAIL))?
}

/// メッセージ専用のウィンドウには、`WM_ENDSESSION` が届かない。
fn open(on_close: OnClose) -> Result<HWND> {
    // SAFETY: クラス名は NUL で終わる定数で、OS が登録済み。
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("Static"),
            None,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )
    }?;
    // ウィンドウはプロセスが終わるまで残るので、解放しない。
    let on_close = Box::into_raw(Box::new(on_close)) as usize;
    // SAFETY: hwnd を作ったスレッドから呼んでいる。on_close は解放されない。
    unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), 1, on_close) }.ok()?;
    Ok(hwnd)
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    on_close: usize,
) -> LRESULT {
    // WM_ENDSESSION の wparam が 0 なら、閉じるのは取りやめになった。
    if message == WM_CLOSE || (message == WM_ENDSESSION && wparam.0 != 0) {
        // SAFETY: open が渡した OnClose を指す。解放されないので、ずっと有効。
        let on_close = unsafe { &*(on_close as *const OnClose) };
        on_close();
        return LRESULT(0);
    }
    // SAFETY: サブクラスプロシージャが受け取った引数を、そのまま次へ渡す。
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_QUERYENDSESSION};

    use super::*;

    #[test]
    fn only_a_real_end_of_the_session_closes() {
        let (sender, closed) = mpsc::channel();
        let hwnd = start(move || {
            // 受け手は、このテストのスレッド。
            let _ = sender.send(());
        })
        .unwrap();
        let send = |message, wparam| {
            // SAFETY: 自分のウィンドウに、ポインターを含まないメッセージを送る。
            unsafe { SendMessageW(HWND(hwnd as _), message, Some(WPARAM(wparam)), None) }.0
        };
        assert_eq!(send(WM_QUERYENDSESSION, 0), 1, "閉じてよいと答える");
        send(WM_ENDSESSION, 0);
        assert!(closed.try_recv().is_err());
        send(WM_ENDSESSION, 1);
        assert!(closed.try_recv().is_ok());
    }
}
