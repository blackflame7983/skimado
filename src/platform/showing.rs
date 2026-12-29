//! ドックが今出している画像の印。設定画面の見本を、ドックに合わせるために使う。
//!
//! ドックと設定画面は別のプロセスなので、名前の付いた共有メモリに置く。画像の場所や名前は書かず、ファイルにも残さない。
//! ドックが終わると、消える。

use std::sync::{
    LazyLock,
    atomic::{AtomicU64, Ordering::Relaxed},
};

use windows::{
    Win32::{
        Foundation::{HANDLE, INVALID_HANDLE_VALUE},
        System::Memory::{
            CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS,
            MapViewOfFile, OpenFileMappingW, PAGE_READWRITE, UnmapViewOfFile,
        },
    },
    core::{HSTRING, Owned, Result},
};

/// 覚えておく数。
const SLOTS: usize = 64;

/// 何の印かと、印。使っていない所は、どちらも 0。
type Table = [[AtomicU64; 2]; SLOTS];

/// つないだ共有メモリ。
struct Mapped {
    table: *const Table,
    _mapping: Owned<HANDLE>,
}

// SAFETY: 中身は AtomicU64 だけで、どのスレッドから読み書きしてもよい。
unsafe impl Send for Mapped {}
// SAFETY: 同上。
unsafe impl Sync for Mapped {}

impl Mapped {
    /// 書くためのもの。なければ作る。
    fn create() -> Result<Self> {
        let size = size_of::<Table>() as u32;
        // SAFETY: 名前は NUL で終わり、呼び出しの間は有効。返ったハンドルは Owned が閉じる。
        let mapping = unsafe {
            Owned::new(CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                size,
                &name(),
            )?)
        };
        Self::map(mapping, true)
    }

    /// 読むためのもの。ドックがまだ何も書いていなければ、エラー。
    fn open() -> Result<Self> {
        // SAFETY: `create` と同じ。
        let mapping = unsafe { Owned::new(OpenFileMappingW(FILE_MAP_READ.0, false, &name())?) };
        Self::map(mapping, false)
    }

    fn map(mapping: Owned<HANDLE>, writes: bool) -> Result<Self> {
        let access = if writes {
            FILE_MAP_WRITE
        } else {
            FILE_MAP_READ
        };
        // SAFETY: mapping は開いたばかり。Table より小さい共有メモリなら、失敗する。
        let view = unsafe { MapViewOfFile(*mapping, access, 0, 0, size_of::<Table>()) };
        if view.Value.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        Ok(Self {
            table: view.Value.cast(),
            _mapping: mapping,
        })
    }

    fn table(&self) -> &Table {
        // SAFETY: ページの先頭なので、位置はそろっている。大きさは map で確かめ、破棄するまで外さない。
        // どんなビットの並びも、AtomicU64 として正しい。
        unsafe { &*self.table }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        let view = MEMORY_MAPPED_VIEW_ADDRESS {
            Value: self.table.cast_mut().cast(),
        };
        // SAFETY: map でつないだもので、参照は self より長く残らない。
        let _ = unsafe { UnmapViewOfFile(view) };
    }
}

/// 試験が、動いているドックのものに触れないようにする。
fn name() -> HSTRING {
    match cfg!(test) {
        true => format!("Local\\Skimado.Pictures.{}", std::process::id()).into(),
        false => "Local\\Skimado.Pictures".into(),
    }
}

/// `key` のものとして、`mark` を出していることにする。UI スレッドからだけ呼ぶ。
///
/// 作れなければ、見本がドックに合わないだけなので、続ける。
pub fn write(key: u64, mark: u64) {
    static MAPPED: LazyLock<Option<Mapped>> = LazyLock::new(|| {
        Mapped::create()
            .inspect_err(|error| log::warn!("画像の印を置けません: {error}"))
            .ok()
    });
    let Some(mapped) = &*MAPPED else { return };
    let table = mapped.table();
    let mut slots = table.iter();
    let own = slots.find(|[used, _]| matches!(used.load(Relaxed), 0) || used.load(Relaxed) == key);
    // いっぱいなら、どれかを捨てる。
    let [used, shown] = own.unwrap_or(&table[key as usize % SLOTS]);
    // 途中で読まれても、合うファイルがないだけで済む。
    used.store(key, Relaxed);
    shown.store(mark, Relaxed);
}

/// `key` のものとして出している印。ドックが動いていないか、まだ出していなければ `None`。
pub fn read(key: u64) -> Option<u64> {
    let mapped = Mapped::open().ok()?;
    let mut slots = mapped.table().iter();
    let [_, shown] = slots.find(|[used, _]| used.load(Relaxed) == key)?;
    Some(shown.load(Relaxed)).filter(|&mark| mark != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_mark_of_each_key_is_read_back() {
        assert_eq!(read(u64::MAX), None);
        write(u64::MAX, 1);
        write(u64::MAX - 1, 2);
        write(u64::MAX, 3);
        assert_eq!(read(u64::MAX), Some(3));
        assert_eq!(read(u64::MAX - 1), Some(2));
        assert_eq!(read(u64::MAX - 2), None);
    }
}
