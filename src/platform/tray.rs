//! 通知領域のアイコンとメニュー。
//!
//! メニューは、開いている間ずっと呼び出し元のスレッドを占有する。ドックの描画を止めないように、
//! 専用のスレッドで動かす。

use crate::text;

use std::{
    cell::Cell,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
    },
    thread::{self, JoinHandle},
};

use windows::{
    Win32::{
        Foundation::{E_FAIL, HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint},
        UI::{
            HiDpi::{GetDpiForMonitor, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI},
            Shell::{
                DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE,
                NIM_SETFOCUS, NIM_SETVERSION, NIN_SELECT, NINF_KEY, NOTIFY_ICON_MESSAGE,
                NOTIFYICON_VERSION_4, NOTIFYICONDATAW, RemoveWindowSubclass, SetWindowSubclass,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW,
                DestroyWindow, DispatchMessageW, EndMenu, GetForegroundWindow, GetMessageW, HICON,
                HMENU, HWND_BROADCAST, KillTimer, LR_DEFAULTCOLOR, MF_STRING, MSG, PostMessageW,
                PostQuitMessage, RegisterWindowMessageW, SM_CXSMICON, SetForegroundWindow,
                SetTimer, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
                WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_NCDESTROY,
                WM_NULL, WM_TIMER, WS_POPUP,
            },
        },
    },
    core::{Error, HSTRING, Owned, PCWSTR, Result, w},
};

const SUBCLASS_ID: usize = 1;
const ICON_ID: u32 = 1;

/// アイコンへの操作を知らせる通知。種類は `lparam` の下位 16 ビット。
const WM_TRAY: u32 = WM_APP;

/// アイコンをキーボードで選んだ。
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;

const RETRY_TIMER: usize = 1;
const RETRY_DELAY_MS: u32 = 1000;

/// `CreateIconFromResourceEx` に渡す、アイコンの形式の版。文書が決めている値。
const ICON_VERSION: u32 = 0x0003_0000;

/// 大きさの違う絵を収めた `.ico`。
const ICON_FILE: &[u8] = include_bytes!("../../assets/skimado.ico");

/// 見えないウィンドウが受け取った知らせ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    /// 更新があるときだけ、メニューに出る。
    Update,
    Settings,
    Quit,
    /// ほかのプロセスからの「カレンダーを今すぐ読んで」。メニューからは出ない。
    RefreshCalendars,
}

/// ほかのプロセスが「今すぐ読んで」を送るときの、通知の名前。
const REFRESH: PCWSTR = w!("Skimado.RefreshCalendars");

/// メニューの並び。項目の番号は、1 から数えた位置。
const MENU: [(text::Label, TrayCommand); 3] = [
    (text::tray::update, TrayCommand::Update),
    (text::tray::settings, TrayCommand::Settings),
    (text::tray::quit, TrayCommand::Quit),
];

/// 更新があるか。トレイのスレッドが、メニューを出すときに見る。
static HAS_UPDATE: AtomicBool = AtomicBool::new(false);

/// メニューに「更新」を出すかを決める。
pub fn offer_update(is_offered: bool) {
    HAS_UPDATE.store(is_offered, Ordering::Relaxed);
}

/// 通知領域のアイコン。破棄すると消える。
pub struct Tray {
    window: HWND,
    thread: Option<JoinHandle<()>>,
}

impl Tray {
    /// アイコンを出す。Explorer がまだ動いていなければ、動いてから出る。
    ///
    /// `on_command` はトレイのスレッドで呼ばれる。`Tray` の破棄はそのスレッドの終わりを待つので、
    /// `on_command` の中で、破棄する側のスレッドを待ってはいけない。
    pub fn start(on_command: impl Fn(TrayCommand) + Send + 'static) -> Result<Self> {
        let (opened, window) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("tray".into())
            .spawn(move || run(Box::new(on_command), &opened))?;
        let window = window
            .recv()
            .map_err(|_| Error::new(E_FAIL, text::tray::thread_stopped()))??;
        Ok(Self {
            window: HWND(window as _),
            thread: Some(thread),
        })
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: ポインターを渡さない。失敗するのは、ウィンドウがもうないときだけ。
        let _ = unsafe { PostMessageW(Some(self.window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            // パニックしたときの報告は、パニックフックに任せる。
            let _ = thread.join();
        }
    }
}

/// サブクラスプロシージャが使う値。
struct Hook {
    on_command: Box<dyn Fn(TrayCommand)>,
    /// Explorer がタスクバーを作り直したときに送る通知の番号。
    taskbar_created: u32,
    /// 「カレンダーを今すぐ読んで」の通知の番号。登録できなければ 0。
    refresh: u32,
    menu_open: Cell<bool>,
}

/// トレイのスレッドの本体。ウィンドウの `HWND` を `opened` に送り、閉じられるまで動く。
fn run(on_command: Box<dyn Fn(TrayCommand)>, opened: &Sender<Result<isize>>) {
    // SAFETY: 名前は NUL で終わる定数。
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    // SAFETY: 名前は NUL で終わる定数。
    let refresh = unsafe { RegisterWindowMessageW(REFRESH) };
    let hook = Hook {
        on_command,
        taskbar_created,
        refresh,
        menu_open: Cell::new(false),
    };
    let window = open_window(&hook);
    // 受け手は Tray::start の recv なので、送信は失敗しない。
    let _ = opened.send(window.clone().map(|hwnd| hwnd.0 as isize));
    let Ok(hwnd) = window else {
        return;
    };
    show_icon(hwnd);

    let mut message = MSG::default();
    // SAFETY: 書き込み先はローカル変数。WM_QUIT なら 0、失敗なら -1 が返る。
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        // SAFETY: message は GetMessageW が書いたもの。
        unsafe { DispatchMessageW(&message) };
    }
    // ウィンドウが hook より長く残らないようにする。ふつうは、もうない。
    // SAFETY: hwnd は、このスレッドが作ったウィンドウ。なければエラーが返る。
    let _ = unsafe { DestroyWindow(hwnd) };
}

/// 通知を受け取るための、表示しないウィンドウを作る。`hook` はウィンドウより長く残す。
///
/// メッセージ専用のウィンドウには、`TaskbarCreated` が届かない。
fn open_window(hook: &Hook) -> Result<HWND> {
    if hook.taskbar_created == 0 {
        return Err(Error::from_thread());
    }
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
    // SAFETY: hwnd を作ったスレッドから呼んでいる。hook はウィンドウより長く残る。
    unsafe {
        SetWindowSubclass(
            hwnd,
            Some(subclass_proc),
            SUBCLASS_ID,
            std::ptr::from_ref(hook) as usize,
        )
    }
    .ok()?;
    Ok(hwnd)
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    hook: usize,
) -> LRESULT {
    // SAFETY: open_window が渡した Hook を指す。run が、ウィンドウより長く残す。
    let hook = unsafe { &*(hook as *const Hook) };
    match message {
        // 開いているメニューのループも、この関数にメッセージを配る。二重に開こうとすると、すぐに
        // 戻って NIM_SETFOCUS を送り、開いているメニューからフォーカスを奪う。
        WM_TRAY if opens_menu(lparam) && !hook.menu_open.get() => {
            // WM_CONTEXTMENU の wparam は、文書では未定義だが、公式の見本は位置として読む。
            let (x, y) = (wparam.0 as i16, (wparam.0 >> 16) as i16);
            hook.menu_open.set(true);
            let chosen = choose(hwnd, x.into(), y.into());
            hook.menu_open.set(false);
            if let Some(command) = chosen {
                (hook.on_command)(command);
            }
            return LRESULT(0);
        }
        WM_TIMER if wparam.0 == RETRY_TIMER => show_icon(hwnd),
        _ if message == hook.taskbar_created => show_icon(hwnd),
        _ if hook.refresh != 0 && message == hook.refresh => {
            (hook.on_command)(TrayCommand::RefreshCalendars);
        }
        WM_CLOSE => {
            // 開いているメニューがあると、run のループに戻れない。
            // SAFETY: 引数がない。メニューがなければエラーが返る。
            let _ = unsafe { EndMenu() };
        }
        WM_DESTROY => {
            notify(NIM_DELETE, &icon_data(hwnd));
            // SAFETY: 引数は終了コードだけ。
            unsafe { PostQuitMessage(0) };
        }
        WM_NCDESTROY => {
            // SAFETY: SetWindowSubclass に渡したものと同じ関数と番号で外す。
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(subclass_proc), id) };
        }
        _ => {}
    }
    // SAFETY: サブクラスプロシージャが受け取った引数を、そのまま次へ渡す。
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

/// 動いているドックに「カレンダーを今すぐ読んで」を送る。設定画面から使う。
///
/// 受け手がいなくても失敗しない。Skimado 以外のウィンドウは、知らない番号として捨てる。
pub fn post_refresh() -> Result<()> {
    // SAFETY: 名前は NUL で終わる定数。
    let message = unsafe { RegisterWindowMessageW(REFRESH) };
    if message == 0 {
        return Err(Error::from_thread());
    }
    // SAFETY: すべてのトップレベルウィンドウに送る。ポインターは渡さない。
    unsafe { PostMessageW(Some(HWND_BROADCAST), message, WPARAM(0), LPARAM(0)) }
}

/// メニューを出す操作か。左クリック、右クリック、キーボードの順。
fn opens_menu(lparam: LPARAM) -> bool {
    matches!(
        u32::from(lparam.0 as u16),
        NIN_SELECT | WM_CONTEXTMENU | NIN_KEYSELECT
    )
}

/// アイコンを出す。できなければ、あとでやり直す。
///
/// Explorer が動いていても、サインインの直後で忙しいと失敗しうる。そのときは `TaskbarCreated` が
/// もう届かないので、待つだけでは足りない。
fn show_icon(hwnd: HWND) {
    match add_icon(hwnd) {
        Ok(()) => {
            // SAFETY: 自分のウィンドウのタイマーだけを止める。なければエラーが返る。
            let _ = unsafe { KillTimer(Some(hwnd), RETRY_TIMER) };
        }
        Err(error) => {
            log::debug!("トレイのアイコンを出せないので、あとでやり直します: {error}");
            // SAFETY: 関数を渡さないので、WM_TIMER が届くだけ。同じ番号なら置き換わる。
            unsafe { SetTimer(Some(hwnd), RETRY_TIMER, RETRY_DELAY_MS, None) };
        }
    }
}

fn add_icon(hwnd: HWND) -> Result<()> {
    let picture = picture()?;
    let mut data = NOTIFYICONDATAW {
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
        uCallbackMessage: WM_TRAY,
        hIcon: *picture,
        ..icon_data(hwnd)
    };
    for (to, from) in data.szTip.iter_mut().zip("Skimado".encode_utf16()) {
        *to = from;
    }
    // TaskbarCreated は、メインモニターの倍率が変わったときにも届く。前のアイコンが残っていると、
    // 同じ番号では追加できない。
    notify(NIM_DELETE, &data);
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    if notify(NIM_ADD, &data) && notify(NIM_SETVERSION, &data) {
        Ok(())
    } else {
        Err(Error::new(E_FAIL, text::tray::explorer_silent()))
    }
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        ..Default::default()
    }
}

fn notify(message: NOTIFY_ICON_MESSAGE, data: &NOTIFYICONDATAW) -> bool {
    // SAFETY: cbSize は data の大きさと同じ。
    unsafe { Shell_NotifyIconW(message, data) }.as_bool()
}

/// タスクバーの倍率に合う大きさのアイコン。通知領域は、メインモニターのタスクバーにある。
fn picture() -> Result<Owned<HICON>> {
    let (mut dpi, mut dpi_y) = (0, 0);
    // SAFETY: 書き込み先は2つともローカル変数。
    let size = unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y)?;
        GetSystemMetricsForDpi(SM_CXSMICON, dpi)
    };
    icon(size)
}

/// 一辺が `size` の、Skimado のアイコン。
pub(super) fn icon(size: i32) -> Result<Owned<HICON>> {
    let image = best_image(ICON_FILE, size as u32)
        .ok_or_else(|| Error::new(E_FAIL, text::tray::icon_unreadable()))?;
    // SAFETY: image は、.ico の中の絵1枚分。共有しないアイコンなので、持ち主は呼び出し側だけ。
    unsafe {
        CreateIconFromResourceEx(image, true, ICON_VERSION, size, size, LR_DEFAULTCOLOR)
            .map(|icon| Owned::new(icon))
    }
}

/// `.ico` の中から、縮めて使える最も小さい絵を選ぶ。なければ最も大きい絵。
fn best_image(file: &[u8], wanted: u32) -> Option<&[u8]> {
    const HEADER: usize = 6;
    let count = u16::from_le_bytes(file.get(4..HEADER)?.try_into().ok()?);
    let (_, entry) = file
        .get(HEADER..)?
        .as_chunks::<16>()
        .0
        .iter()
        .take(count.into())
        .map(|entry| {
            // 1 バイトに収まらない 256 は、0 と書く決まり。
            let width = if entry[0] == 0 { 256 } else { entry[0].into() };
            (width, entry)
        })
        .min_by_key(|(width, _)| (*width < wanted, width.abs_diff(wanted)))?;
    let number = |at: usize| Some(u32::from_le_bytes(entry[at..at + 4].try_into().ok()?) as usize);
    let (size, start) = (number(8)?, number(12)?);
    file.get(start..start.checked_add(size)?)
}

/// メニューを出し、閉じるまで待つ。何も選ばなければ `None`。
fn choose(hwnd: HWND, x: i32, y: i32) -> Option<TrayCommand> {
    let menu = menu(HAS_UPDATE.load(Ordering::Relaxed))
        .inspect_err(|error| log::error!("トレイのメニューを作れません: {error}"))
        .ok()?;
    // SAFETY: hwnd はこのスレッドのウィンドウで、menu は閉じるまで生きている。
    let id = unsafe {
        // 前面にしないと、外側をクリックしてもメニューが閉じない。
        let _ = SetForegroundWindow(hwnd);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let id = TrackPopupMenu(*menu, flags, x, y, None, hwnd, None);
        // これがないと、次に出したメニューがすぐに閉じる。
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        id
    };
    let chosen = item(id.0 as usize);
    // 見えないウィンドウが前面に残ると、キー入力の行き先がなくなる。設定画面が開くときは、
    // 設定画面が前面になる。
    // SAFETY: 引数がない。
    let still_foreground = unsafe { GetForegroundWindow() } == hwnd;
    let opens_settings = matches!(chosen, Some(TrayCommand::Settings | TrayCommand::Update));
    if still_foreground && !opens_settings {
        notify(NIM_SETFOCUS, &icon_data(hwnd));
    }
    chosen
}

fn menu(has_update: bool) -> Result<Owned<HMENU>> {
    // SAFETY: 作ったメニューの持ち主は、呼び出し側だけ。
    let menu = unsafe { Owned::new(CreatePopupMenu()?) };
    for (index, (label, command)) in MENU.iter().enumerate() {
        if *command == TrayCommand::Update && !has_update {
            continue;
        }
        let label = HSTRING::from(label());
        // SAFETY: label は NUL で終わり、写しが取られるまで生きている。
        unsafe { AppendMenuW(*menu, MF_STRING, index + 1, &label) }?;
    }
    Ok(menu)
}

/// `TrackPopupMenu` が返す番号から、選ばれた項目を決める。0 は、何も選ばなかったことを表す。
fn item(id: usize) -> Option<TrayCommand> {
    let (_, command) = MENU.get(id.checked_sub(1)?)?;
    Some(*command)
}

#[cfg(test)]
mod tests {
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    use windows::Win32::UI::{
        Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect},
        WindowsAndMessaging::{
            GetMenuItemCount, GetMenuItemID, GetMenuStringW, MF_BYPOSITION, SendMessageW,
            WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONUP,
        },
    };

    use super::*;

    /// 利用者に見える文字と、選んだときに起きることの組。
    fn visible_items(menu: &HMENU) -> Vec<(String, Option<TrayCommand>)> {
        // SAFETY: menu は、呼び出し側が持っているメニュー。文字は text の長さまでしか書かれない。
        unsafe {
            (0..GetMenuItemCount(Some(*menu)))
                .map(|position| {
                    let mut text = [0; 64];
                    let length =
                        GetMenuStringW(*menu, position as u32, Some(&mut text), MF_BYPOSITION);
                    (
                        String::from_utf16_lossy(&text[..length as usize]),
                        item(GetMenuItemID(*menu, position) as usize),
                    )
                })
                .collect()
        }
    }

    #[test]
    fn each_label_runs_its_own_command() {
        let all = [
            ("更新", TrayCommand::Update),
            ("設定", TrayCommand::Settings),
            ("終了", TrayCommand::Quit),
        ];
        let all = all.map(|(label, command)| (label.to_owned(), Some(command)));
        assert_eq!(visible_items(&menu(true).unwrap()), all);
        // 更新がなくても、残りの項目の番号は変わらない。
        assert_eq!(visible_items(&menu(false).unwrap()), all[1..]);
    }

    #[test]
    fn dismissing_the_menu_chooses_nothing() {
        assert_eq!(item(0), None);
    }

    #[test]
    fn click_and_keyboard_open_the_menu() {
        let event = |event: u32| opens_menu(LPARAM((ICON_ID << 16 | event) as isize));
        // NIN_SELECT、NIN_KEYSELECT、WM_CONTEXTMENU の値。
        assert!([0x400, 0x401, 0x7B].into_iter().all(event));
        // 1回のクリックに付いてくる通知で、二重に開かない。
        assert!(
            ![WM_MOUSEMOVE, WM_LBUTTONUP, WM_RBUTTONUP]
                .into_iter()
                .any(event)
        );
    }

    #[test]
    fn picture_is_never_enlarged_if_a_larger_one_exists() {
        // PNG の幅は、16 バイト目からのビッグエンディアン。
        let width = |wanted| {
            let image = best_image(ICON_FILE, wanted).unwrap();
            u32::from_be_bytes(image[16..20].try_into().unwrap())
        };
        assert_eq!([16, 20, 24, 32, 48].map(width), [16, 20, 24, 32, 48]);
        assert_eq!(width(28), 32);
        assert_eq!(width(100), 256);
        assert_eq!(width(512), 256);
    }

    #[test]
    fn broken_icon_file_is_not_read() {
        assert_eq!(best_image(&ICON_FILE[..100], 16), None);
        assert_eq!(best_image(&[], 16), None);
    }

    /// ほかのプロセスからの「今すぐ読んで」が、見えないウィンドウに届く。
    ///
    /// 実行: `cargo test tray -- --ignored`（通知領域にアイコンが一瞬出る）
    #[test]
    #[ignore = "通知領域にアイコンを出す"]
    fn asking_to_refresh_reaches_the_hidden_window() {
        let (sender, received) = mpsc::channel();
        let tray = Tray::start(move |command| {
            // 受け手は、このテストのスレッド。
            let _ = sender.send(command);
        })
        .unwrap();
        post_refresh().unwrap();
        // 送った先は自分のスレッドのウィンドウなので、そのスレッドが配るまで待つ。
        let got = received.recv_timeout(Duration::from_secs(5));
        assert_eq!(got, Ok(TrayCommand::RefreshCalendars));
        assert!(received.try_recv().is_err(), "1回だけ届く");
        drop(tray);
    }

    /// 実行: `cargo test tray -- --ignored`（通知領域にアイコンが一瞬出る）
    #[test]
    #[ignore = "通知領域にアイコンを出す"]
    fn icon_stays_until_the_tray_is_dropped() {
        let tray = Tray::start(|_| {}).unwrap();
        let hwnd = tray.window;
        let visible = || {
            let id = NOTIFYICONIDENTIFIER {
                cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
                hWnd: hwnd,
                uID: ICON_ID,
                ..Default::default()
            };
            // SAFETY: cbSize は id の大きさと同じ。
            unsafe { Shell_NotifyIconGetRect(&id) }.is_ok()
        };
        let appears = || {
            let start = Instant::now();
            while !visible() && start.elapsed() < Duration::from_secs(3) {
                thread::sleep(Duration::from_millis(10));
            }
            visible()
        };
        assert!(appears(), "アイコンが出ない");

        // Explorer が消したことにしてから、タスクバーを作り直した通知を送る。
        assert!(notify(NIM_DELETE, &icon_data(hwnd)));
        assert!(!visible());
        // SAFETY: 名前は NUL で終わる定数。送り先は自分のウィンドウで、ポインターを渡さない。
        unsafe {
            let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
            SendMessageW(hwnd, taskbar_created, None, None);
        }
        assert!(appears(), "アイコンが出し直されない");

        drop(tray);
        assert!(!visible(), "アイコンが残っている");
    }
}
