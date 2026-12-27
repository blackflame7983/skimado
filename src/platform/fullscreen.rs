//! ドックのモニターを覆う全画面のウィンドウを探し、その変化を見張る。

use std::{
    fmt, process,
    sync::{
        OnceLock,
        atomic::{AtomicIsize, Ordering},
    },
};

use async_channel::Sender;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM},
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook},
            WindowsAndMessaging::{
                CHILDID_SELF, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE,
                EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, EnumWindows, GWL_EXSTYLE,
                GWL_STYLE, GetClassNameW, GetWindowLongPtrW, GetWindowThreadProcessId,
                HWND_NOTOPMOST, HWND_TOPMOST, OBJID_WINDOW, WINDOW_EX_STYLE, WINDOW_STYLE,
                WINEVENT_OUTOFCONTEXT, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_MAXIMIZE, WS_MINIMIZE,
                WS_VISIBLE,
            },
        },
    },
    core::{BOOL, Error, Owned, Result},
};

use super::{monitors, window_hook};
use crate::{
    app::AppEvent,
    surface::{self, PhysRect, WindowLook},
};

/// `on_event` の送り先。コールバックには値を渡せないので、ここに置く。
static EVENTS: OnceLock<Sender<AppEvent>> = OnceLock::new();

/// 最後に見張り始めたウィンドウの `HWND`。まだなければ 0。
static WATCHED: AtomicIsize = AtomicIsize::new(0);

/// 全画面のウィンドウを調べ直すきっかけ。
///
/// どれも、あるかどうかの答えとしては使わない。たとえば `ABN_FULLSCREENAPP` の「終わった」は、
/// 全画面を残したまま、別のモニターを触ったときにも届きうる。
#[derive(Debug, Clone, Copy)]
pub enum CoverHint {
    /// `ABN_FULLSCREENAPP` の「始まる」。
    AppBarOpening,
    /// `ABN_FULLSCREENAPP` の「終わった」。
    AppBarClosing,
    /// 前面のウィンドウが変わった。
    Foreground,
    /// 覆っているウィンドウが動いた。
    CoverMoved,
    /// 覆っているウィンドウが消えたか、隠れた。
    CoverGone,
}

/// ドックの重なり順。
#[derive(Debug)]
pub enum Layer {
    /// ほかのウィンドウより前。
    Topmost,
    /// 全画面のウィンドウに譲って、その後ろ。
    Behind(Cover),
}

impl Layer {
    /// `dock` があるモニターを今調べて、あるべき重なり順に変える。
    pub fn update(&mut self, dock: PhysRect) -> Result<()> {
        // 見張り始める前に終わった全画面を見落とさないように、変えたあとでもう一度調べる。
        loop {
            let found = find(dock)?;
            let current = match self {
                Self::Topmost => None,
                Self::Behind(cover) => Some(cover.hwnd),
            };
            if found == current {
                return Ok(());
            }
            *self = match found {
                Some(hwnd) => Self::Behind(Cover::watch(hwnd)?),
                None => Self::Topmost,
            };
            match self {
                Self::Topmost => log::info!("全画面が終わったので、最前面に戻ります"),
                Self::Behind(cover) => log::info!("全画面のウィンドウに譲ります: {cover:?}"),
            }
        }
    }

    /// `SetWindowPos` に渡す、ドックを入れる位置。
    pub(super) fn insert_after(&self) -> HWND {
        match self {
            Self::Topmost => HWND_TOPMOST,
            // 最前面のウィンドウの後ろに入れても、ドックの最前面は外れない。相手が先に最前面を
            // やめると、その前に出てしまう。
            Self::Behind(cover) if is_topmost(cover.hwnd) => HWND_NOTOPMOST,
            Self::Behind(cover) => cover.hwnd,
        }
    }
}

/// モニターを覆っているウィンドウ。持っている間だけ、その変化を見張る。
pub struct Cover {
    hwnd: HWND,
    _hooks: [Owned<HWINEVENTHOOK>; 3],
}

/// ログに出す。題名は、見ているものの名前を含むことがあるので出さない。
impl fmt::Debug for Cover {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {:?}", class_name(self.hwnd), self.hwnd)
    }
}

impl Cover {
    fn watch(hwnd: HWND) -> Result<Self> {
        let mut process = 0;
        // SAFETY: 書き込み先はローカル変数。無効な HWND を渡してもよい関数。
        let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
        // 0 のまま使うと、すべてのスレッドを見張ってしまう。
        if thread == 0 {
            return Err(Error::from_thread());
        }
        let hooks = [
            watch_events(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, process, thread)?,
            // カーソルの移動でも届く通知なので、相手のスレッドに絞る。
            watch_events(
                EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_LOCATIONCHANGE,
                process,
                thread,
            )?,
            // 仮想デスクトップの切り替えでは、隠すのは相手ではない。めったに届かないので絞らない。
            watch_events(EVENT_OBJECT_CLOAKED, EVENT_OBJECT_CLOAKED, 0, 0)?,
        ];
        WATCHED.store(hwnd.0 as isize, Ordering::Relaxed);
        Ok(Self {
            hwnd,
            _hooks: hooks,
        })
    }
}

/// 前面のウィンドウの変化を `events` に送り始める。戻り値を破棄するとやめる。
pub(super) fn watch_foreground(events: Sender<AppEvent>) -> Result<Owned<HWINEVENTHOOK>> {
    EVENTS.get_or_init(|| events);
    watch_events(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, 0, 0)
}

/// 通知は、呼び出したスレッドがメッセージを待つ間に届く。破棄も同じスレッドで行う。
fn watch_events(first: u32, last: u32, process: u32, thread: u32) -> Result<Owned<HWINEVENTHOOK>> {
    // SAFETY: on_event は関数なので、ずっと有効。OUTOFCONTEXT では、モジュールを渡さない。
    let hook = unsafe {
        SetWinEventHook(
            first,
            last,
            None,
            Some(on_event),
            process,
            thread,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if hook.is_invalid() {
        return Err(Error::from_thread());
    }
    // SAFETY: 作ったばかりで、ほかに持ち主がいない。
    Ok(unsafe { Owned::new(hook) })
}

/// 中でパニックするとプロセスが止まるので、判別して送るだけにする。
unsafe extern "system" fn on_event(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    let hint = if event == EVENT_SYSTEM_FOREGROUND {
        CoverHint::Foreground
    } else if hwnd.0 as isize != WATCHED.load(Ordering::Relaxed)
        || object != OBJID_WINDOW.0
        || child != CHILDID_SELF as i32
    {
        return;
    } else if event == EVENT_OBJECT_LOCATIONCHANGE {
        CoverHint::CoverMoved
    } else {
        CoverHint::CoverGone
    };
    if let Some(events) = EVENTS.get() {
        // 受け手がなくなるのは、終了するときだけ。
        let _ = events.try_send(AppEvent::CoverInvalidated(hint));
    }
}

/// `dock` があるモニターで、ドックがすぐ後ろに入るべき、全画面のウィンドウ。
fn find(dock: PhysRect) -> Result<Option<HWND>> {
    let (screen, work_area) = monitors::areas_at(dock)?;
    let large = windows_front_to_back()?.into_iter().filter_map(|hwnd| {
        // 調べる間に消えたウィンドウは、何も覆っていない。
        let rect = window_hook::window_rect(hwnd).ok()?;
        // 数百個のウィンドウすべてのクラス名を読むと、数十 ms かかることがある【実測】。
        if !rect.contains(work_area) {
            return None;
        }
        // 自分のウィンドウは、ドックの帯だけを見せている間も、モニターを覆っている。
        if is_own(hwnd) {
            return None;
        }
        let class = class_name(hwnd);
        let look = look(hwnd, rect, &class);
        if look.visible {
            let covers = look.covers(screen);
            log::debug!("作業領域を覆う矩形: 全画面={covers} {class} {hwnd:?} {look:?}");
        }
        Some((hwnd, look))
    });
    Ok(surface::cover(large, screen, work_area))
}

/// Skimado のウィンドウか。
fn is_own(hwnd: HWND) -> bool {
    let mut process = 0;
    // SAFETY: 書き込み先はローカル変数。無効な HWND を渡してもよい関数。
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
    process == process::id()
}

pub(super) fn windows_front_to_back() -> Result<Vec<HWND>> {
    unsafe extern "system" fn push(hwnd: HWND, windows: LPARAM) -> BOOL {
        // SAFETY: 下の呼び出しが渡した Vec を指す。列挙の間、ほかから触られない。
        unsafe { (*(windows.0 as *mut Vec<HWND>)).push(hwnd) };
        true.into()
    }

    let mut windows = Vec::new();
    // SAFETY: push は呼び出しの間だけ呼ばれ、windows はその間生きている。
    unsafe { EnumWindows(Some(push), LPARAM(&raw mut windows as isize)) }?;
    Ok(windows)
}

pub(super) fn look(hwnd: HWND, rect: PhysRect, class: &str) -> WindowLook {
    // SAFETY: 無効な HWND を渡してもよい関数。
    let style = WINDOW_STYLE(unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32);
    WindowLook {
        rect,
        visible: style.contains(WS_VISIBLE),
        minimized: style.contains(WS_MINIMIZE),
        maximized: style.contains(WS_MAXIMIZE),
        cloaked: is_cloaked(hwnd),
        // WS_EX_LAYERED を付けずに、この印だけを付ける重ね合わせもある。
        click_through: ex_style(hwnd).contains(WS_EX_TRANSPARENT),
        desktop: matches!(class, "Progman" | "WorkerW"),
    }
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut reason = 0u32;
    // SAFETY: 渡す大きさは、書き込み先の reason の大きさと同じ。
    let result = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut reason).cast(),
            size_of_val(&reason) as u32,
        )
    };
    result.is_ok() && reason != 0
}

pub(super) fn is_topmost(hwnd: HWND) -> bool {
    ex_style(hwnd).contains(WS_EX_TOPMOST)
}

pub(super) fn ex_style(hwnd: HWND) -> WINDOW_EX_STYLE {
    // SAFETY: 無効な HWND を渡してもよい関数。
    WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32)
}

pub(super) fn class_name(hwnd: HWND) -> String {
    let mut name = [0; 256];
    // SAFETY: 書き込み先の大きさは、スライスの長さとして渡る。
    let length = unsafe { GetClassNameW(hwnd, &mut name) };
    String::from_utf16_lossy(&name[..length as usize])
}
