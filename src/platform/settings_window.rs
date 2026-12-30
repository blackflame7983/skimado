//! 設定画面のウィンドウ。タイトルバーと枠は、Windows に任せる。

use std::cell::RefCell;

use raw_window_handle::HasWindowHandle;
use windows::{
    Win32::{
        Foundation::{COLORREF, HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Dwm::{
            DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWINDOWATTRIBUTE,
            DwmSetWindowAttribute,
        },
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{
                FindWindowExW, GetClientRect, GetPropW, HICON, ICON_BIG, ICON_SMALL, IsIconic,
                PostMessageW, RegisterWindowMessageW, RemovePropW, SM_CXICON, SM_CXSMICON,
                SW_RESTORE, SendMessageW, SetForegroundWindow, SetPropW, ShowWindow,
                WM_DISPLAYCHANGE, WM_NCDESTROY, WM_POINTERCAPTURECHANGED, WM_POINTERDOWN,
                WM_POINTERENTER, WM_POINTERLEAVE, WM_SETICON, WM_SETTINGCHANGE,
            },
        },
    },
    core::{BOOL, Owned, PCWSTR, Result, w},
};

use super::{
    touch::{self, TouchSample},
    tray, window_hook,
};

const SUBCLASS_ID: usize = 1;
/// ページを求めるメッセージの名前。番号は、`WPARAM` に入れる。
const ASK: PCWSTR = w!("Skimado.ShowPage");
/// 設定画面のウィンドウに付ける印の名前。
const MARK: PCWSTR = w!("Skimado.Settings");

#[derive(Debug)]
pub enum WindowEvent {
    /// 指が画面に触れたか、動いたか、離れた。タイトルバーと枠に触れた指は含まない。
    Touch(TouchSample),
    /// もう1つの起動が、`show_running` で番号のページを求めた。
    PageAsked(usize),
    /// モニターがつながったか、外れたか、大きさが変わった。
    MonitorsChanged,
}

/// サブクラスプロシージャが使う値。
struct Hook {
    on_event: Box<dyn Fn(WindowEvent)>,
    caption: COLORREF,
    /// `ASK` の番号。
    ask: u32,
    /// タイトルバーでも枠でもない所から触れ始めた指。
    fingers: RefCell<Vec<u32>>,
    _icons: [Owned<HICON>; 2],
}

/// GPUI が開いたウィンドウを、設定画面用に設定する。UI スレッドから呼ぶ。
///
/// `caption` は、`0xRRGGBB` で表したタイトルバーの色。
pub fn install(
    window: &impl HasWindowHandle,
    caption: u32,
    on_event: impl Fn(WindowEvent) + 'static,
) -> Result<()> {
    let hwnd = window_hook::handle(window)?;
    let [_, red, green, blue] = caption.to_be_bytes();
    let caption = COLORREF(u32::from_le_bytes([red, green, blue, 0]));
    // メッセージの処理中にウィンドウが破棄されても使えるように、解放しない。
    let hook = Box::into_raw(Box::new(Hook {
        on_event: Box::new(on_event),
        caption,
        // SAFETY: 名前は NUL で終わる定数。
        ask: unsafe { RegisterWindowMessageW(ASK) },
        fingers: RefCell::default(),
        _icons: set_icons(hwnd)?,
    })) as usize;
    // SAFETY: hwnd を作った UI スレッドから呼んでいる。subclass_proc は関数なので、ずっと有効。
    // hook は subclass_proc が期待する Hook を指し、解放されない。
    unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, hook) }.ok()?;
    // SAFETY: 名前は NUL で終わる定数で、値は、あるかどうかだけを見る。
    unsafe { SetPropW(hwnd, MARK, Some(HANDLE(hwnd.0))) }?;
    darken(hwnd, caption);
    Ok(())
}

/// 設定画面のウィンドウを探す。題名は、画面の言語で変わる。
fn running() -> Option<HWND> {
    let mut last = None;
    loop {
        // SAFETY: クラス名は NUL で終わる定数。前に見つけたウィンドウがなくなっていれば、エラーが返る。
        let next = unsafe { FindWindowExW(None, last, w!("Zed::Window"), None) }.ok()?;
        // SAFETY: 無効な HWND を渡してもよい関数で、名前は NUL で終わる定数。
        if !unsafe { GetPropW(next, MARK) }.is_invalid() {
            return Some(next);
        }
        last = Some(next);
    }
}

/// 動いている設定画面を手前に出し、`page` があれば、その番号のページを求める。まだ開いていなければ、何もしない。
pub fn show_running(page: Option<usize>) {
    let Some(hwnd) = running() else { return };
    // SAFETY: どれも、無効な HWND を渡してもよい関数で、名前は NUL で終わる定数。
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
        let ask = RegisterWindowMessageW(ASK);
        if let Some(page) = page.filter(|_| ask != 0) {
            let _ = PostMessageW(Some(hwnd), ask, WPARAM(page), LPARAM(0));
        }
    }
}

/// タイトルバーとタスクバーに出すアイコン。ウィンドウより長く残す。
fn set_icons(hwnd: HWND) -> Result<[Owned<HICON>; 2]> {
    let set = |kind, metric| -> Result<_> {
        // SAFETY: どれも、値だけを渡す。
        let size = unsafe { GetSystemMetricsForDpi(metric, GetDpiForWindow(hwnd)) };
        let icon = tray::icon(size)?;
        // SAFETY: hwnd は自分のウィンドウで、icon は Hook が持ち続ける。
        unsafe {
            let icon = LPARAM(icon.0 as isize);
            SendMessageW(hwnd, WM_SETICON, Some(WPARAM(kind as usize)), Some(icon));
        }
        Ok(icon)
    };
    Ok([set(ICON_SMALL, SM_CXSMICON)?, set(ICON_BIG, SM_CXICON)?])
}

/// タイトルバーを暗くする。できなければ、Windows で選んだ色のままにする。
fn darken(hwnd: HWND, caption: COLORREF) {
    fn set<T>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, value: T) -> Result<()> {
        // SAFETY: 渡す大きさは、指している value の大きさと同じ。
        unsafe {
            let value = (&raw const value).cast();
            DwmSetWindowAttribute(hwnd, attribute, value, size_of::<T>() as u32)
        }
    }
    let darkened = set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, BOOL::from(true))
        .and_then(|()| set(hwnd, DWMWA_CAPTION_COLOR, caption));
    if let Err(error) = darkened {
        log::debug!("タイトルバーの色を変えられません: {error}");
    }
}

impl Hook {
    /// タイトルバーと枠のほかから触れ始めた指の知らせか。
    ///
    /// 1本の指の知らせは、すべて受け取るか、すべて Windows に任せる。分けると動作が未定義になる。
    fn owns_finger(&self, hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
        if !touch::is_touch(message, wparam) {
            return false;
        }
        let finger = touch::pointer(wparam);
        let mut fingers = self.fingers.borrow_mut();
        let is_owned = fingers.contains(&finger);
        match message {
            WM_POINTERENTER | WM_POINTERDOWN if !is_owned => {
                let starts_here = is_inside(hwnd, touch::client_position(hwnd, lparam));
                if starts_here {
                    fingers.push(finger);
                }
                starts_here
            }
            WM_POINTERLEAVE | WM_POINTERCAPTURECHANGED => {
                fingers.retain(|&other| other != finger);
                is_owned
            }
            _ => is_owned,
        }
    }
}

fn is_inside(hwnd: HWND, (x, y): (i32, i32)) -> bool {
    let mut client = RECT::default();
    // SAFETY: 書き込み先はローカル変数。ウィンドウがなければ、エラーが返る。
    let is_read = unsafe { GetClientRect(hwnd, &mut client) }.is_ok();
    is_read && (0..client.right).contains(&x) && (0..client.bottom).contains(&y)
}

/// 中でパニックするとプロセスが止まるので、判別して、答えるか送るだけにする。
unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    hook: usize,
) -> LRESULT {
    // SAFETY: install が渡した Hook を指す。解放されないので、ずっと有効。
    let hook = unsafe { &*(hook as *const Hook) };
    if hook.owns_finger(hwnd, message, wparam, lparam) {
        if let Some(sample) = touch::read(hwnd, message, wparam, lparam) {
            (hook.on_event)(WindowEvent::Touch(sample));
        }
        return LRESULT(0);
    }
    if message == hook.ask && hook.ask != 0 {
        (hook.on_event)(WindowEvent::PageAsked(wparam.0));
        return LRESULT(0);
    }
    if message == WM_NCDESTROY {
        // SAFETY: SetWindowSubclass に渡したものと同じ関数と番号で外す。
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(subclass_proc), id) };
        // SAFETY: まだ生きている自分のウィンドウから、install が付けた印を外す。
        let _ = unsafe { RemovePropW(hwnd, MARK) };
    }
    // SAFETY: サブクラスプロシージャが受け取った引数を、そのまま次へ渡す。
    let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    match message {
        // GPUI は、Windows の配色が変わると、タイトルバーをそれに合わせ直す。
        WM_SETTINGCHANGE => darken(hwnd, hook.caption),
        WM_DISPLAYCHANGE => (hook.on_event)(WindowEvent::MonitorsChanged),
        _ => {}
    }
    result
}
