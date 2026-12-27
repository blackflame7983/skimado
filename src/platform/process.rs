//! 動いているプロセスの、実行ファイルの名前と場所。

use std::{collections::HashMap, iter};

use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        Storage::Packaging::Appx::GetApplicationUserModelId,
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
    },
    core::{Owned, PWSTR},
};

/// 動いているプロセスの、番号と、実行ファイルの名前と親。
pub(super) fn all() -> HashMap<u32, (String, u32)> {
    let mut found = HashMap::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: 書き込み先は、大きさを入れたローカル変数。スナップショットは、ここで閉じる。
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let snapshot = Owned::new(snapshot);
        let mut next = Process32FirstW(*snapshot, &mut entry);
        while next.is_ok() {
            let name = text(&entry.szExeFile);
            found.insert(entry.th32ProcessID, (name, entry.th32ParentProcessID));
            next = Process32NextW(*snapshot, &mut entry);
        }
    }
    found
}

/// ある時に動いていたプロセス。
#[derive(Default)]
pub struct Processes(HashMap<u32, (String, u32)>);

impl Processes {
    pub fn now() -> Self {
        Self(all())
    }

    /// `process` を起動したものを、近いほうから。番号と、実行ファイルの名前を返す。
    pub fn owners(&self, process: u32) -> impl Iterator<Item = (u32, &str)> {
        let parent = |at: &u32| self.0.get(at).map(|(_, parent)| *parent);
        iter::successors(parent(&process), parent)
            // 番号が使い回されると、親が輪になることがある。
            .take(8)
            .filter_map(|owner| Some((owner, self.0.get(&owner)?.0.as_str())))
    }

    /// `process` の実行ファイルの場所。
    pub fn path(process: u32) -> Option<String> {
        Process::open(process)?.path()
    }

    /// 番号、実行ファイルの名前、親の番号。
    #[cfg(test)]
    pub fn of<const N: usize>(processes: [(u32, &str, u32); N]) -> Self {
        let entry = |(process, file, parent): (u32, &str, u32)| (process, (file.into(), parent));
        Self(processes.map(entry).into())
    }
}

/// 名前と場所だけを調べるために開いたプロセス。
pub(super) struct Process(HANDLE);

impl Process {
    pub(super) fn open(process: u32) -> Option<Self> {
        // SAFETY: ポインターを渡さない。
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) }
            .ok()
            .map(Self)
    }

    /// `icon::load` に渡すもの。ストアアプリなら `shell:AppsFolder\...`、ほかは実行ファイル。
    pub(super) fn source(&self) -> Option<String> {
        match self.app_id() {
            Some(id) => Some(format!(r"shell:AppsFolder\{id}")),
            None => self.path(),
        }
    }

    pub(super) fn app_id(&self) -> Option<String> {
        let mut buffer = [0; 256];
        let mut length = buffer.len() as u32;
        // SAFETY: 書き込み先は、length が表す大きさのローカル変数。
        let found = unsafe {
            GetApplicationUserModelId(self.0, &mut length, Some(PWSTR(buffer.as_mut_ptr())))
        };
        found.is_ok().then(|| text(&buffer))
    }

    pub(super) fn path(&self) -> Option<String> {
        // `\\?\` の付かない場所なら、長くてもこれに収まる。
        let mut buffer = [0; 1024];
        let mut length = buffer.len() as u32;
        // SAFETY: 書き込み先は、length が表す大きさのローカル変数。
        unsafe {
            QueryFullProcessImageNameW(
                self.0,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut length,
            )
        }
        .ok()?;
        Some(text(&buffer))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: open で開いたものを、1回だけ閉じる。
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// 最初の 0 までの文字。
pub(super) fn text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&buffer[..end.unwrap_or(buffer.len())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owners_are_followed_until_they_end() {
        let processes = Processes::of([
            (10, "a.exe", 20),
            (20, "b.exe", 30),
            (30, "c.exe", 40),
            // 親が輪になっている。
            (50, "d.exe", 60),
            (60, "e.exe", 50),
        ]);
        let owners = |process| processes.owners(process).map(|(_, file)| file);
        assert!(owners(10).eq(["b.exe", "c.exe"]));
        assert_eq!(owners(50).count(), 8);
        assert_eq!(owners(99).count(), 0);
        let own = std::process::id();
        assert!(Processes::now().owners(own).next().is_some());
        assert!(Processes::path(own).is_some());
    }
}
