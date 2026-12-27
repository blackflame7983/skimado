//! 入っているアプリの一覧。スタートメニューの「すべて」に並ぶものと同じ。

use windows::{
    Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{
            BHID_EnumItems, IEnumShellItems, IShellItem, SIGDN, SIGDN_NORMALDISPLAY,
            SIGDN_PARENTRELATIVEPARSING, StrCmpLogicalW,
        },
    },
    core::{HSTRING, Result},
};

use super::{
    com::Apartment,
    icon::shell_item,
    process::{self, Process},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub name: String,
    /// `launch` に渡すと、このアプリが開く。
    pub target: String,
}

/// すべてのアプリを、名前の順に並べる。
///
/// 300 個で 0.4 秒ほどかかるので、バックグラウンドのスレッドから呼ぶ。
pub fn list() -> Result<Vec<App>> {
    let _com = Apartment::enter()?;
    let folder: IShellItem = shell_item("shell:AppsFolder")?;
    // SAFETY: 渡す識別子は定数。
    let items: IEnumShellItems = unsafe { folder.BindToHandler(None, &BHID_EnumItems) }?;
    let mut apps = Vec::new();
    loop {
        let mut item = [None];
        // SAFETY: 書き込み先は、長さの分かるローカルの配列。終わりに来ると、何も入らない。
        unsafe { items.Next(&mut item, None) }?;
        let [Some(item)] = item else {
            break;
        };
        // 名前を読めないものは、選びようがないので飛ばす。
        if let (Ok(name), Ok(id)) = (
            text(&item, SIGDN_NORMALDISPLAY),
            text(&item, SIGDN_PARENTRELATIVEPARSING),
        ) {
            let target = format!(r"shell:AppsFolder\{id}");
            apps.push(App { name, target });
        }
    }
    let mut apps: Vec<_> = apps
        .into_iter()
        .map(|app| (HSTRING::from(&app.name), app))
        .collect();
    apps.sort_by(|(a, _), (b, _)| {
        // SAFETY: 渡す文字列は、呼び出しのあとまで生きている。
        unsafe { StrCmpLogicalW(a, b) }.cmp(&0)
    });
    Ok(apps.into_iter().map(|(_, app)| app).collect())
}

/// `names` のどれかと同じ名前のアプリの、`target`。前にある名前を優先する。
pub fn find<'a>(apps: &'a [App], names: &[&str]) -> Option<&'a str> {
    let named = |name: &&str| apps.iter().find(|app| app.name.eq_ignore_ascii_case(name));
    names.iter().find_map(named).map(|app| &*app.target)
}

/// エクスプローラーに出る、`target` の名前。アプリなら、`list` の名前と同じ。
///
/// つながらない場所を指していると時間がかかるので、バックグラウンドのスレッドから呼ぶ。
pub fn name(target: &str) -> Result<String> {
    let _com = Apartment::enter()?;
    name_here(target)
}

/// `name` と同じ。COM を初期化してあるスレッドから呼ぶ。MTA では、`name` は必ず失敗する。
pub(super) fn name_here(target: &str) -> Result<String> {
    text(&shell_item(target)?, SIGDN_NORMALDISPLAY)
}

/// `app_id` を名乗るアプリの、`icon::load` に渡すもの。MTA のスレッドから呼ぶ。
///
/// Windows に入っているアプリの一覧にない ID を名乗るアプリもある。そのときは、動いているプロセスから、
/// ID と同じ名前の実行ファイルを探す。
pub(super) fn icon_source(app_id: &str) -> Option<String> {
    let app = format!(r"shell:AppsFolder\{app_id}");
    // 空の ID では、一覧のフォルダーそのものになる。
    if !app_id.is_empty() && name_here(&app).is_ok() {
        return Some(app);
    }
    process::all()
        .into_iter()
        .filter(|(_, (file, _))| is_named(file, app_id))
        .filter_map(|(process, _)| Process::open(process)?.path())
        // 場所の違うものが動いていても、いつも同じものを選ぶ。
        .min()
}

/// 実行ファイルの名前 `file` が、`app_id` と同じ名前か。区切りと、大文字と小文字の違いは見ない。
///
/// `Company.Product` の形の ID と、実行ファイルの名前かパスのままの ID がある。
fn is_named(file: &str, app_id: &str) -> bool {
    let letters = |name: &str| -> String {
        let name = name.rsplit('\\').next().unwrap_or(name).to_lowercase();
        let name = name.strip_suffix(".exe").unwrap_or(&name);
        name.chars()
            .filter(|letter| letter.is_alphanumeric())
            .collect()
    };
    let name = letters(app_id);
    !name.is_empty() && letters(file) == name
}

fn text(item: &IShellItem, form: SIGDN) -> Result<String> {
    // SAFETY: 返る文字列の持ち主は呼び出し側。写してから、1回だけ解放する。
    unsafe {
        let text = item.GetDisplayName(form)?;
        let copy = text.to_string();
        CoTaskMemFree(Some(text.as_ptr().cast()));
        Ok(copy?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::icon;

    #[test]
    fn every_app_has_a_name_and_a_target_that_opens_it() {
        let apps = list().unwrap();
        assert!(apps.len() > 5, "{} 個だけ", apps.len());
        for app in &apps {
            assert!(!app.name.is_empty(), "{}", app.target);
        }
        // 端のほうと、識別名が URL のもの。
        let urls = apps.iter().filter(|app| app.target.contains("://"));
        for app in apps.iter().rev().take(3).chain(urls.take(3)) {
            assert_eq!(name(&app.target).unwrap(), app.name);
            assert!(icon::load(&app.target, 32).is_ok(), "{}", app.target);
        }
    }

    #[test]
    fn running_app_is_found_by_the_name_in_its_id() {
        for (file, id, expected) in [
            ("Some Player.exe", "Some.Player", true),
            ("player.exe", "Player.exe", true),
            ("player.exe", r"C:\Some Folder\Player.exe", true),
            ("プレーヤー.exe", "プレーヤー", true),
            ("Some Player Helper.exe", "Some.Player", false),
            ("Player.exe", "Some.Player", false),
            ("....exe", "...", false),
        ] {
            assert_eq!(is_named(file, id), expected, "{file} {id}");
        }
    }

    /// 再生中の曲のスレッドは MTA。
    #[test]
    fn icon_comes_from_the_list_of_apps_or_from_the_running_file() {
        let _com = Apartment::enter_shared().unwrap();
        let exe = std::env::current_exe().unwrap();
        let name = exe.file_name().unwrap().to_str().unwrap();
        let found = icon_source(name).unwrap();
        assert_eq!(found.to_lowercase(), exe.to_str().unwrap().to_lowercase());
        assert_eq!(icon_source("Skimado.NoSuchApp"), None);
        assert_eq!(icon_source(""), None);

        const EXPLORER: &str = "Microsoft.Windows.Explorer";
        let listed = format!(r"shell:AppsFolder\{EXPLORER}");
        assert_eq!(icon_source(EXPLORER), Some(listed));
    }

    #[test]
    fn earlier_name_is_preferred() {
        let app = |name: &str| App {
            name: name.into(),
            target: format!("{name} の場所"),
        };
        let apps = [app("ChatGPT"), app("Codex"), app("Claude Notes")];
        assert_eq!(find(&apps, &["codex", "ChatGPT"]), Some("Codex の場所"));
        assert_eq!(find(&apps, &["Claude"]), None);
    }

    #[test]
    fn files_are_named_without_their_folder() {
        let ico = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/skimado.ico");
        assert!(name(ico).unwrap().starts_with("skimado"));
        assert!(name(r"C:\Skimado-no-such-dir\app.exe").is_err());
    }
}
