//! デスクトップの絵を、小さく縮めて受け取る。
//!
//! 壁紙の設定やファイルは読まない。動く壁紙のアプリは、そこを変えずに、デスクトップのウィンドウに直接
//! 描く。DWM のサムネイルなら、どの壁紙でも、今見えているものが、縮んだ形で届く。

use std::{
    io,
    sync::mpsc::{self, Sender},
    thread::{self, JoinHandle},
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        Graphics::{
            Dwm::{
                DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION,
                DWM_TNP_RECTSOURCE, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
                DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
            },
            Gdi::{
                CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, GetDC, ReleaseDC,
                SelectObject,
            },
        },
        Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow},
        System::Threading::GetCurrentThreadId,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, FindWindowW, GetMessageW,
            GetWindowRect, KillTimer, MSG, PM_NOREMOVE, PW_RENDERFULLCONTENT, PeekMessageW,
            PostThreadMessageW, SW_SHOWNOACTIVATE, SetTimer, ShowWindow, WM_QUIT, WM_TIMER,
            WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
        },
    },
    core::{Error, Owned, Result, w},
};

use super::icon::{self, Icon};
use crate::surface::PhysRect;

/// サムネイルを頼んでから、描かれるまで待つ時間。
const SETTLING: Duration = Duration::from_millis(100);
/// 読めなかったときに、次に試すまでの時間。Explorer が動き直すまでは、デスクトップがない。
const RETRY: Duration = Duration::from_secs(5);

/// デスクトップの絵を、受け取り続ける。破棄すると止まる。
pub struct Mirror {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Mirror {
    /// `screen` の所のデスクトップを、`width`×`height` に縮めて、`on_picture` に渡し続ける。
    ///
    /// `on_picture` は、専用のスレッドで呼ばれ、次に読むまでの時間を返す。
    pub fn start(
        screen: PhysRect,
        [width, height]: [u32; 2],
        on_picture: impl FnMut(Icon) -> Duration + Send + 'static,
    ) -> io::Result<Self> {
        let (started, thread_id) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("wallpaper".into())
            .spawn(move || run(screen, [width, height], on_picture, &started))?;
        let thread_id = thread_id.recv().map_err(io::Error::other)?;
        Ok(Self {
            thread_id,
            thread: Some(thread),
        })
    }
}

impl Drop for Mirror {
    fn drop(&mut self) {
        // SAFETY: ポインターを渡さない。失敗するのは、スレッドがもうないときだけ。
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            // パニックしたときの報告は、パニックフックに任せる。
            let _ = thread.join();
        }
    }
}

/// スレッドの本体。止められるまで、読んでは待つ。
fn run(
    screen: PhysRect,
    size: [u32; 2],
    mut on_picture: impl FnMut(Icon) -> Duration,
    started: &Sender<u32>,
) {
    // メッセージの待ち行列は、初めて調べたときにできる。先に作らないと、止める知らせが届かない。
    let mut message = MSG::default();
    // SAFETY: 書き込み先はローカル変数。
    let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
    // SAFETY: 引数はない。受け手は Mirror::start の recv なので、送信は失敗しない。
    let _ = started.send(unsafe { GetCurrentThreadId() });
    let mut reflection: Option<Reflection> = None;
    let mut has_failed = false;
    loop {
        // Explorer が動き直すと、デスクトップのウィンドウも作り直される。
        let current = reflection.take().filter(Reflection::is_current);
        let wait = match current.map(|kept| (kept.read(), kept)) {
            Some((Ok(picture), kept)) => {
                reflection = Some(kept);
                has_failed = false;
                on_picture(picture)
            }
            Some((Err(error), _)) => {
                report(&error, &mut has_failed);
                RETRY
            }
            None => match Reflection::open(screen, size) {
                Ok(opened) => {
                    reflection = Some(opened);
                    SETTLING
                }
                Err(error) => {
                    report(&error, &mut has_failed);
                    RETRY
                }
            },
        };
        if !sleep(wait) {
            return;
        }
    }
}

/// 続けて失敗している間は、最初の1回だけを、ふだんのログに残す。
fn report(error: &Error, has_failed: &mut bool) {
    if !std::mem::replace(has_failed, true) {
        log::warn!("デスクトップの絵を読めません: {error}");
    }
}

/// `time` の間、メッセージを処理しながら待つ。止めるように頼まれたら `false`。
///
/// ウィンドウのあるスレッドがメッセージを処理しないと、全体に知らせを送るアプリを待たせる。
fn sleep(time: Duration) -> bool {
    // SAFETY: ウィンドウも関数も渡さないので、このスレッドに WM_TIMER が届くだけ。
    let timer = unsafe { SetTimer(None, 0, time.as_millis() as u32, None) };
    let mut message = MSG::default();
    // SAFETY: 書き込み先はローカル変数。WM_QUIT なら 0、失敗なら -1 が返る。
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        if message.message == WM_TIMER && message.wParam.0 == timer {
            // SAFETY: このスレッドで始めたタイマー。
            let _ = unsafe { KillTimer(None, timer) };
            return true;
        }
        // SAFETY: message は GetMessageW が書いたもの。
        unsafe { DispatchMessageW(&message) };
    }
    false
}

/// デスクトップを縮めて映している、画面の外のウィンドウ。
struct Reflection {
    /// 映しているものと、開いたときの、その場所。
    desktop: HWND,
    whole: RECT,
    window: HWND,
    thumbnail: isize,
    size: [i32; 2],
}

impl Reflection {
    fn open(screen: PhysRect, size: [u32; 2]) -> Result<Self> {
        let desktop = desktop()?;
        let [width, height] = size.map(|side| side as i32);
        let whole = place(desktop)?;
        // 画面の外でも、DWM は映す。前面にもタスクバーにも出ない。
        // SAFETY: クラス名は NUL で終わる定数で、OS が登録済み。
        let window = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("Static"),
                None,
                WS_POPUP,
                -32000,
                -32000,
                width,
                height,
                None,
                None,
                None,
                None,
            )
        }?;
        let mut reflection = Self {
            desktop,
            whole,
            window,
            thumbnail: 0,
            size: [width, height],
        };
        // SAFETY: window は、このスレッドが作ったウィンドウ。戻り値は、前に見えていたか。
        let _ = unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
        // SAFETY: どちらも、今あるウィンドウ。
        reflection.thumbnail = unsafe { DwmRegisterThumbnail(window, desktop) }?;
        let shown = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION
                | DWM_TNP_RECTSOURCE
                | DWM_TNP_OPACITY
                | DWM_TNP_VISIBLE
                | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            },
            rcSource: RECT {
                left: screen.left - whole.left,
                top: screen.top - whole.top,
                right: screen.right - whole.left,
                bottom: screen.bottom - whole.top,
            },
            opacity: 255,
            fVisible: true.into(),
            fSourceClientAreaOnly: false.into(),
        };
        // SAFETY: 渡す構造体は、呼び出しの間だけ使われる。
        unsafe { DwmUpdateThumbnailProperties(reflection.thumbnail, &shown) }?;
        Ok(reflection)
    }

    /// ほかのモニターを抜き差しすると、デスクトップの左上が動き、映す所がずれる。
    fn is_current(&self) -> bool {
        desktop().is_ok_and(|desktop| desktop == self.desktop)
            && place(self.desktop).is_ok_and(|place| place == self.whole)
    }

    /// 今、映っているもの。
    fn read(&self) -> Result<Icon> {
        let [width, height] = self.size;
        // SAFETY: 画面の DC と、それに合わせた DC とビットマップを作り、どれも、ここで解放する。ビットマップは、
        // DC から外してから読む。window は、このスレッドが作ったウィンドウ。
        unsafe {
            let screen = GetDC(None);
            let canvas = CreateCompatibleDC(Some(screen));
            let bitmap = Owned::new(CreateCompatibleBitmap(screen, width, height));
            let last = SelectObject(canvas, (*bitmap).into());
            let is_read = PrintWindow(
                self.window,
                canvas,
                PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT),
            );
            let is_read = is_read.ok();
            SelectObject(canvas, last);
            let _ = DeleteDC(canvas);
            ReleaseDC(None, screen);
            is_read?;
            icon::pixels(&bitmap)
        }
    }
}

impl Drop for Reflection {
    fn drop(&mut self) {
        // SAFETY: どちらも、このスレッドで作ったもの。登録の前に失敗していれば、解除は失敗するだけ。
        unsafe {
            let _ = DwmUnregisterThumbnail(self.thumbnail);
            let _ = DestroyWindow(self.window);
        }
    }
}

fn place(window: HWND) -> Result<RECT> {
    let mut place = RECT::default();
    // SAFETY: 書き込み先はローカル変数。
    unsafe { GetWindowRect(window, &mut place) }?;
    Ok(place)
}

/// 壁紙とアイコンのあるウィンドウ。
fn desktop() -> Result<HWND> {
    // SAFETY: クラス名は NUL で終わる定数。
    unsafe { FindWindowW(w!("Progman"), None) }
}
