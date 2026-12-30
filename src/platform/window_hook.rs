//! GPUI のウィンドウを、フォーカスを奪わないドックに変える。

use std::mem;

use async_channel::Sender;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Win32::{
        Foundation::{E_HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute},
            Gdi::{CreateRectRgn, SetWindowRgn},
        },
        UI::{
            Accessibility::HWINEVENTHOOK,
            Controls::RegisterPointerDeviceNotifications,
            Shell::{
                ABN_FULLSCREENAPP, ABN_POSCHANGED, DefSubclassProc, RemoveWindowSubclass,
                SetWindowSubclass,
            },
            WindowsAndMessaging::{
                GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, GetWindowRect, IsIconic,
                IsWindowVisible, MA_NOACTIVATE, PA_NOACTIVATE, RegisterWindowMessageW,
                SIZE_RESTORED, SW_HIDE, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE,
                SWP_NOMOVE, SWP_NOSIZE, SendMessageW, SetWindowLongPtrW, SetWindowPos, ShowWindow,
                WINDOW_LONG_PTR_INDEX, WM_ACTIVATE, WM_APP, WM_DISPLAYCHANGE, WM_DPICHANGED,
                WM_HOTKEY, WM_MOUSEACTIVATE, WM_NCDESTROY, WM_POINTERACTIVATE,
                WM_POINTERDEVICECHANGE, WM_SIZE, WM_WINDOWPOSCHANGED, WS_EX_NOACTIVATE, WS_POPUP,
            },
        },
    },
    core::{Error, Owned, Result, w},
};

#[cfg(debug_assertions)]
use super::tray::TrayCommand;
use super::{
    fullscreen::{self, CoverHint, Layer},
    hotkey, touch,
};
use crate::{app::AppEvent, surface::PhysRect, text};

const SUBCLASS_ID: usize = 1;

/// Explorer が AppBar に送る通知。種類は `wparam` の `ABN_*`。
pub(super) const WM_APPBAR: u32 = WM_APP;

/// `tests/work_area.rs` がパニックを起こすために送る。
#[cfg(debug_assertions)]
const WM_TEST_PANIC: u32 = WM_APP + 1;

/// `tests/work_area.rs` が、トレイのメニューを開かずに「終了」を選ぶために送る。
#[cfg(debug_assertions)]
const WM_TEST_QUIT: u32 = WM_APP + 2;

/// サブクラスプロシージャが使う値。
struct Hook {
    events: Sender<AppEvent>,
    /// Explorer がタスクバーを作り直したときに送る通知の番号。
    taskbar_created: u32,
    _foreground: Owned<HWINEVENTHOOK>,
}

/// 活性化しないように設定を終えたウィンドウ。
pub struct DockWindow(pub(super) HWND);

/// GPUI が開いた非表示のウィンドウを、ドック用に設定する。UI スレッドから呼ぶ。
pub fn install(window: &impl HasWindowHandle, events: Sender<AppEvent>) -> Result<DockWindow> {
    let hwnd = handle(window)?;
    set_window_long(hwnd, GWL_STYLE, WS_POPUP.0)?;
    // SAFETY: hwnd は、開いたばかりの自分のウィンドウ。
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    set_window_long(hwnd, GWL_EXSTYLE, ex_style | WS_EX_NOACTIVATE.0)?;

    let corner = DWMWCP_DONOTROUND;
    // SAFETY: 渡す大きさは、指している corner の大きさと同じ。
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corner).cast(),
            size_of_val(&corner) as u32,
        )
    }?;

    // SAFETY: 名前は NUL で終わる定数。
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    if taskbar_created == 0 {
        return Err(Error::from_thread());
    }
    let foreground = fullscreen::watch_foreground(events.clone())?;
    // メッセージの処理中にウィンドウが破棄されても使えるように、解放しない。
    let hook = Box::into_raw(Box::new(Hook {
        events,
        taskbar_created,
        _foreground: foreground,
    })) as usize;
    // SAFETY: hwnd を作った UI スレッドから呼んでいる。subclass_proc は関数なので、ずっと有効。
    // hook は subclass_proc が期待する Hook を指し、解放されない。
    unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, hook) }.ok()?;
    // タッチの USB は映像と別に抜き差しされる。WM_DISPLAYCHANGE は、映像の変化しか知らせない。
    // SAFETY: hwnd は自分のウィンドウ。ポインターを渡さない。
    unsafe { RegisterPointerDeviceNotifications(hwnd, false) }?;
    Ok(DockWindow(hwnd))
}

/// GPUI のウィンドウの `HWND`。
pub(super) fn handle(window: &impl HasWindowHandle) -> Result<HWND> {
    match window.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => Ok(HWND(handle.hwnd.get() as _)),
        _ => Err(Error::new(E_HANDLE, text::platform::not_window())),
    }
}

impl DockWindow {
    /// 活性化せずに、外形が `rect` と一致するように、`layer` の重なり順で表示する。
    ///
    /// 見えるのも触れられるのも、その中の `visible` だけになる。
    ///
    /// 呼び出しの中で `WM_SIZE` などが同期的に届く。`App` を借用していると GPUI がその通知を
    /// 捨てるので、借用していないフォアグラウンドタスクから呼ぶ。
    pub fn show_at(&self, rect: PhysRect, visible: PhysRect, layer: &Layer) -> Result<()> {
        // 絞る前に表示すると、触れない所までドックが受け取ってしまう。
        self.clip(rect, visible)?;
        // SAFETY: どちらも、無効な HWND を渡してもよい関数。
        let (shown, minimized) = unsafe {
            (
                IsWindowVisible(self.0).as_bool(),
                IsIconic(self.0).as_bool(),
            )
        };
        if !shown || minimized {
            // 最小化中に動かして WM_SIZE がもう一度届くと、GPUI は描画を再開できなくなる。
            if !minimized {
                self.set_pos(rect, layer)?;
            }
            // 最初の ShowWindow では、OS が WM_SIZE と WM_MOVE を送る。SWP_SHOWWINDOW で表示すると、
            // その最初が終了時の SW_HIDE になり、GPUI が片付いたあとに届いてエラーがログに出る。
            // モニターが外れると、OS がドックを最小化することがある。SW_SHOWNA では元に戻らない。
            // SAFETY: ポインターを渡さない。戻り値は直前に見えていたかどうかで、失敗を表さない。
            let _ = unsafe { ShowWindow(self.0, SW_SHOWNOACTIVATE) };
        }
        // 倍率が変わると、GPUI が OS の提案サイズに合わせて動かす。
        if window_rect(self.0)? != rect {
            self.set_pos(rect, layer)?;
        }
        self.restack(layer)?;
        // GPUI は、WM_SIZE が届いたときだけ描画の倍率を更新する。上で大きさを直したあとに
        // WM_DPICHANGED が届くと、大きさはもう変わらないので、倍率が古いまま残る。
        let size = LPARAM((rect.height() as isize) << 16 | rect.width() as isize);
        // SAFETY: hwnd は自分のウィンドウ。WM_SIZE はポインターを含まない。
        unsafe {
            SendMessageW(
                self.0,
                WM_SIZE,
                Some(WPARAM(SIZE_RESTORED as usize)),
                Some(size),
            )
        };
        Ok(())
    }

    /// 位置と大きさを変えずに、重なり順だけを `layer` に合わせる。呼び出し元の条件は `show_at` と同じ。
    pub fn restack(&self, layer: &Layer) -> Result<()> {
        // 最前面にいるのに入れ直すと、あとから開いたメニューなどの前に出てしまう。
        if matches!(layer, Layer::Topmost) && fullscreen::is_topmost(self.0) {
            return Ok(());
        }
        // SAFETY: ポインターを渡さない。どちらかのウィンドウがなければ、エラーが返る。
        unsafe {
            SetWindowPos(
                self.0,
                Some(layer.insert_after()),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        }
    }

    /// 呼び出し元の条件は `show_at` と同じ。
    pub fn hide(&self) {
        // SAFETY: ポインターを渡さない。戻り値は直前に見えていたかどうかで、失敗を表さない。
        let _ = unsafe { ShowWindow(self.0, SW_HIDE) };
    }

    /// 外形が `rect` のウィンドウの、見える範囲と触れられる範囲を `visible` に絞る。
    fn clip(&self, rect: PhysRect, visible: PhysRect) -> Result<()> {
        let region = if visible == rect {
            None
        } else {
            // SAFETY: ポインターを渡さない。
            let region = unsafe {
                CreateRectRgn(
                    visible.left - rect.left,
                    visible.top - rect.top,
                    visible.right - rect.left,
                    visible.bottom - rect.top,
                )
            };
            if region.is_invalid() {
                return Err(Error::from_thread());
            }
            // SAFETY: 作ったばかりで、ほかに持ち主がいない。
            Some(unsafe { Owned::new(region) })
        };
        // SAFETY: hwnd は自分のウィンドウ。None なら、絞りを外す。
        if unsafe { SetWindowRgn(self.0, region.as_deref().copied(), true) } == 0 {
            return Err(Error::from_thread());
        }
        // 成功すると、持ち主が OS に変わる。
        mem::forget(region);
        Ok(())
    }

    fn set_pos(&self, rect: PhysRect, layer: &Layer) -> Result<()> {
        // SAFETY: ポインターを渡さない。どちらかのウィンドウがなければ、エラーが返る。
        unsafe {
            SetWindowPos(
                self.0,
                Some(layer.insert_after()),
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                SWP_NOACTIVATE | SWP_FRAMECHANGED,
            )
        }
    }
}

pub(super) fn window_rect(hwnd: HWND) -> Result<PhysRect> {
    let mut rect = RECT::default();
    // SAFETY: 書き込み先はローカル変数。ウィンドウがなければ、エラーが返る。
    unsafe { GetWindowRect(hwnd, &mut rect) }?;
    Ok(rect.into())
}

fn set_window_long(hwnd: HWND, index: WINDOW_LONG_PTR_INDEX, value: u32) -> Result<()> {
    // SAFETY: GWL_STYLE と GWL_EXSTYLE だけを渡す。どちらもポインターを含まない。
    let previous = unsafe { SetWindowLongPtrW(hwnd, index, value as isize) };
    // GPUI が作るウィンドウのスタイルは、どちらも 0 ではない。0 は失敗を表す。
    if previous == 0 {
        return Err(Error::from_thread());
    }
    Ok(())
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
    let send = |event| {
        // 受け手がなくなるのは、終了するときだけ。
        let _ = hook.events.try_send(event);
    };
    match message {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_POINTERACTIVATE => return LRESULT(PA_NOACTIVATE as isize),
        _ if touch::is_touch(message, wparam) => {
            if let Some(sample) = touch::read(hwnd, message, wparam, lparam) {
                send(AppEvent::Touch(sample));
            }
            return LRESULT(0);
        }
        WM_HOTKEY if wparam.0 == hotkey::DASHBOARD as usize => {
            send(AppEvent::ToggleDashboard);
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            // SAFETY: SetWindowSubclass に渡したものと同じ関数と番号で外す。
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(subclass_proc), id) };
        }
        #[cfg(debug_assertions)]
        WM_TEST_PANIC => panic!("確認テストによるパニック"),
        #[cfg(debug_assertions)]
        WM_TEST_QUIT => send(AppEvent::Tray(TrayCommand::Quit)),
        _ => {}
    }
    // SAFETY: サブクラスプロシージャが受け取った引数を、そのまま次へ渡す。
    let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    match message {
        WM_APPBAR if wparam.0 == ABN_POSCHANGED as usize => send(AppEvent::LayoutInvalidated),
        WM_APPBAR if wparam.0 == ABN_FULLSCREENAPP as usize => {
            send(AppEvent::CoverInvalidated(match lparam.0 {
                0 => CoverHint::AppBarClosing,
                _ => CoverHint::AppBarOpening,
            }));
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => send(AppEvent::LayoutInvalidated),
        WM_POINTERDEVICECHANGE => {
            send(AppEvent::TouchDeviceChanged);
            send(AppEvent::LayoutInvalidated);
        }
        _ if message == hook.taskbar_created => send(AppEvent::ReservationLost),
        WM_WINDOWPOSCHANGED => send(AppEvent::WindowPosChanged),
        WM_ACTIVATE => send(AppEvent::ActivationChanged),
        _ => {}
    }
    result
}
