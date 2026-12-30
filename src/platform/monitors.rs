//! つながっているモニターを調べる。

use std::{collections::HashMap, fs, io, path::PathBuf};

use windows::{
    Win32::{
        Devices::Display::{
            DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
            DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO,
            DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
            DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo,
            GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
        },
        Foundation::{ERROR_ACCESS_DENIED, LPARAM, RECT, WIN32_ERROR},
        Graphics::Gdi::{
            EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
            MONITORINFO, MONITORINFOEXW, MonitorFromRect,
        },
        UI::{
            Controls::{POINTER_DEVICE_INFO, POINTER_DEVICE_TYPE_TOUCH},
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
                SetProcessDpiAwarenessContext,
            },
            Input::Pointer::GetPointerDevices,
            WindowsAndMessaging::MONITORINFOF_PRIMARY,
        },
    },
    core::{BOOL, Result},
};

use super::package;
use crate::surface::{Monitor, MonitorId, PhysRect, Topology};

/// このプロセスが読むモニターの大きさを、物理ピクセルにする。GPUI を動かさないプロセスが、初めに呼ぶ。
pub fn use_physical_pixels() {
    // SAFETY: 決まった値を渡すだけ。
    let result =
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if let Err(error) = result {
        log::debug!("DPI の扱いを変えられません: {error}");
    }
}

/// 名前を決められないタッチのモニターを使ったときに、名前の代わりに残すもの。
const NAMELESS: &str = "?";

pub fn topology() -> Result<Topology> {
    let screens = match screens() {
        // リモート接続の間は取れない。名前がなくても、タッチの有無でモニターを選べる。
        Err(error) if error.code() == ERROR_ACCESS_DENIED.to_hresult() => None,
        screens => Some(screens?),
    };
    let touch = touch_monitors()?;
    let monitors = handles()?
        .into_iter()
        .map(|handle| {
            let info = monitor_info(handle)?;
            let screen = screens.as_ref().map(|screens| {
                let screen = screens.get(&string(&info.szDevice));
                screen.cloned().unwrap_or_default()
            });
            Ok(Monitor {
                id: MonitorId(handle.0 as isize),
                is_hdr: screen.as_ref().is_some_and(|screen| screen.is_hdr),
                name: screen.map(|screen| screen.name),
                rect: info.monitorInfo.rcMonitor.into(),
                dpi: dpi(handle)?,
                primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                touch: touch.contains(&handle),
            })
        })
        .collect::<Result<_>>()?;
    let last = record_path().and_then(|path| fs::read_to_string(path).ok());
    let last = last.as_deref().map(str::trim).unwrap_or_default();
    let mut topology = Topology {
        monitors,
        had_touch: !last.is_empty(),
    };
    let has_touch = topology.has_touch();
    match topology.touch_name() {
        Some(name) if name == last => {}
        Some(name) => {
            if let Err(error) = save_record(name) {
                log::warn!("タッチのモニターの名前を残せません: {error}");
            }
        }
        // 名前がなくても、2台あっても、使ったことだけは残す。
        None if last.is_empty() && has_touch => {
            if let Err(error) = save_record(NAMELESS) {
                log::warn!("タッチのモニターがあったことを残せません: {error}");
            }
        }
        None if last.is_empty() => {}
        None => {
            if topology.recall_touch(last) {
                log::debug!("タッチの相手がわからないので、前と同じモニターを使います: {last}");
            }
        }
    }
    Ok(topology)
}

fn save_record(name: &str) -> io::Result<()> {
    let path = record_path().ok_or(io::ErrorKind::NotFound)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, format!("{name}\n"))
}

/// 最後にタッチ対応だったサブモニターの表示名を、1行だけ残すファイル。
///
/// 起動したときに、もう取り違えていることもあるので、終わっても残す。
fn record_path() -> Option<PathBuf> {
    Some(package::records_dir()?.join("touch-monitor.txt"))
}

/// `rect` があるモニターの、全体と作業領域。
pub fn areas_at(rect: PhysRect) -> Result<(PhysRect, PhysRect)> {
    // SAFETY: 渡す矩形は、呼び出しの間生きている。
    let monitor = unsafe { MonitorFromRect(&rect.into(), MONITOR_DEFAULTTONEAREST) };
    let info = monitor_info(monitor)?.monitorInfo;
    Ok((info.rcMonitor.into(), info.rcWork.into()))
}

impl From<RECT> for PhysRect {
    fn from(rect: RECT) -> Self {
        Self {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }
}

impl From<PhysRect> for RECT {
    fn from(rect: PhysRect) -> Self {
        Self {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }
}

fn handles() -> Result<Vec<HMONITOR>> {
    unsafe extern "system" fn push(
        handle: HMONITOR,
        _: HDC,
        _: *mut RECT,
        handles: LPARAM,
    ) -> BOOL {
        // SAFETY: 下の呼び出しが渡した Vec を指す。列挙の間、ほかから触られない。
        unsafe { (*(handles.0 as *mut Vec<HMONITOR>)).push(handle) };
        true.into()
    }

    let mut handles = Vec::new();
    // SAFETY: push は呼び出しの間だけ呼ばれ、handles はその間生きている。
    unsafe { EnumDisplayMonitors(None, None, Some(push), LPARAM(&raw mut handles as isize)) }
        .ok()?;
    Ok(handles)
}

fn monitor_info(handle: HMONITOR) -> Result<MONITORINFOEXW> {
    let mut info = MONITORINFOEXW {
        monitorInfo: MONITORINFO {
            cbSize: size_of::<MONITORINFOEXW>() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: cbSize が MONITORINFOEXW の大きさなので、OS は info の中だけに書く。
    unsafe { GetMonitorInfoW(handle, (&raw mut info).cast()) }.ok()?;
    Ok(info)
}

fn dpi(handle: HMONITOR) -> Result<u32> {
    let (mut x, mut y) = (0, 0);
    // SAFETY: 書き込み先は2つともローカル変数。
    unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut x, &mut y) }?;
    Ok(x)
}

/// 映している相手。
#[derive(Clone, Default)]
struct Screen {
    /// EDID の表示名。
    name: String,
    is_hdr: bool,
}

/// HDR で映しているか。広色域で映しているだけのものは、含まない。
fn is_hdr(path: &DISPLAYCONFIG_PATH_INFO) -> Result<bool> {
    const ENABLED: u32 = 1 << 1;
    const WIDE_COLOR: u32 = 1 << 2;
    let mut color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
            size: size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        },
        ..Default::default()
    };
    // SAFETY: ヘッダーの種類と大きさが color の型と一致する。
    let status = unsafe { DisplayConfigGetDeviceInfo((&raw mut color).cast()) };
    WIN32_ERROR(status as u32).ok()?;
    // SAFETY: どちらの読み方でも、同じ大きさの整数。
    let bits = unsafe { color.Anonymous.value };
    Ok(bits & (ENABLED | WIDE_COLOR) == ENABLED)
}

/// `\\.\DISPLAY1` の形の名前から、映している相手を引く表。
fn screens() -> Result<HashMap<String, Screen>> {
    let (mut path_count, mut mode_count) = (0, 0);
    // SAFETY: 書き込み先は2つともローカル変数。
    unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count) }
        .ok()?;
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
    // SAFETY: 要素数は、どちらも確保した Vec の長さと同じ。
    unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    }
    .ok()?;
    paths.truncate(path_count as usize);

    paths
        .iter()
        .map(|path| {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: path.sourceInfo.adapterId,
                    id: path.sourceInfo.id,
                },
                ..Default::default()
            };
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                    adapterId: path.targetInfo.adapterId,
                    id: path.targetInfo.id,
                },
                ..Default::default()
            };
            // SAFETY: ヘッダーの種類と大きさが source の型と一致する。
            let status = unsafe { DisplayConfigGetDeviceInfo((&raw mut source).cast()) };
            WIN32_ERROR(status as u32).ok()?;
            // SAFETY: ヘッダーの種類と大きさが target の型と一致する。
            let status = unsafe { DisplayConfigGetDeviceInfo((&raw mut target).cast()) };
            WIN32_ERROR(status as u32).ok()?;
            Ok((
                string(&source.viewGdiDeviceName),
                Screen {
                    name: string(&target.monitorFriendlyDeviceName),
                    is_hdr: is_hdr(path).unwrap_or_else(|error| {
                        log::debug!("HDR かどうかを読めません: {error}");
                        false
                    }),
                },
            ))
        })
        .collect()
}

/// タッチデバイスが付いたモニター。
fn touch_monitors() -> Result<Vec<HMONITOR>> {
    let mut count = 0;
    // SAFETY: 書き込み先はローカル変数。配列を渡さないと、台数だけが返る。
    unsafe { GetPointerDevices(&mut count, None) }?;
    if count == 0 {
        return Ok(Vec::new());
    }
    let mut devices = vec![POINTER_DEVICE_INFO::default(); count as usize];
    // SAFETY: count は確保した Vec の長さと同じ。
    unsafe { GetPointerDevices(&mut count, Some(devices.as_mut_ptr())) }?;
    Ok(devices
        .iter()
        .filter(|device| device.pointerDeviceType == POINTER_DEVICE_TYPE_TOUCH)
        .map(|device| device.monitor)
        .collect())
}

/// NUL で終わる UTF-16 の固定長配列を文字列に変える。
fn string(text: &[u16]) -> String {
    let end = text
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}
