//! Amazon Music が、通知に載せるために置く絵。

use std::{
    env, fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub path: PathBuf,
    pub changed_at: SystemTime,
}

impl Picture {
    /// `app_id` の Amazon Music が、最後に置いた絵。曲が変わるたびに、同じファイルに書かれる。
    pub fn newest(app_id: &str) -> Option<Self> {
        let local = PathBuf::from(env::var_os("LOCALAPPDATA")?);
        Self::newest_in(&folder(&local, app_id))
    }

    fn newest_in(folder: &Path) -> Option<Self> {
        fs::read_dir(folder)
            .ok()?
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let name = entry.file_name().to_string_lossy().to_lowercase();
                let is_picture = name.starts_with("notification") && name.ends_with(".jpg");
                let changed_at = entry.metadata().ok()?.modified().ok()?;
                is_picture.then(|| Self {
                    path: entry.path(),
                    changed_at,
                })
            })
            .max_by_key(|picture| picture.changed_at)
    }
}

/// Store 版は、`パッケージの名前!アプリの名前` を名乗り、パッケージの中に置く。
fn folder(local: &Path, app_id: &str) -> PathBuf {
    let root = match app_id.split_once('!') {
        Some((package, _)) => local
            .join("Packages")
            .join(package)
            .join(r"LocalCache\Local"),
        None => local.to_owned(),
    };
    root.join(r"Amazon Music\Data\Artwork Cache")
}

#[cfg(test)]
mod tests {
    use std::{fs::File, process, time::Duration};

    use super::*;

    #[test]
    fn each_edition_keeps_its_pictures_in_its_own_folder() {
        let local = Path::new(r"C:\Local");
        assert_eq!(
            folder(local, "Amazon.Music"),
            Path::new(r"C:\Local\Amazon Music\Data\Artwork Cache")
        );
        assert_eq!(
            folder(local, "Vendor.Music_id!Vendor.Music"),
            Path::new(
                r"C:\Local\Packages\Vendor.Music_id\LocalCache\Local\Amazon Music\Data\Artwork Cache"
            )
        );
    }

    #[test]
    fn newest_picture_for_notifications_is_chosen() {
        let folder = env::temp_dir().join(format!("skimado-artwork-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        let start = SystemTime::now() - Duration::from_secs(100);
        for (name, seconds) in [
            ("notificationA.jpg", 10),
            ("notificationB.JPG", 20),
            ("notificationC.png", 30),
            ("albumArt.jpg", 40),
        ] {
            let file = File::create(folder.join(name)).unwrap();
            file.set_modified(start + Duration::from_secs(seconds))
                .unwrap();
        }
        let newest = Picture::newest_in(&folder);
        fs::remove_dir_all(&folder).unwrap();
        assert!(newest.unwrap().path.ends_with("notificationB.JPG"));
        assert!(Picture::newest_in(&folder).is_none(), "もうない");
    }
}
