//! フォルダーの中の画像と、出す順番。

use std::{
    cmp::Ordering,
    fs,
    hash::{DefaultHasher, Hash as _, Hasher as _},
    io,
    os::windows::fs::MetadataExt as _,
    path::{Path, PathBuf},
};

use crate::config::is_picture;

const HIDDEN: u32 = 0x2;
/// 開くとダウンロードが始まる、クラウドにだけあるファイル。
const REMOTE: u32 = 0x40_0000 | 0x4_0000 | 0x1000;

/// 選んだ場所にある画像。
#[derive(Debug, Default, PartialEq)]
pub struct Album {
    /// 名前の順。
    pub files: Vec<PathBuf>,
    /// この PC にまだないので、除いたものがあるか。
    pub has_remote: bool,
}

/// `path` がファイルなら、それだけ。フォルダーなら、すぐ下にある画像。
pub fn read(path: &Path) -> io::Result<Album> {
    if !fs::metadata(path)?.is_dir() {
        return Ok(Album {
            files: vec![path.to_owned()],
            has_remote: false,
        });
    }
    let mut album = Album::default();
    for entry in fs::read_dir(path)? {
        let Ok(entry) = entry else { continue };
        let file = entry.path();
        // Windows では、一覧と一緒に読めている値が返る。ファイルは開かない。
        let Ok(about) = entry.metadata() else {
            continue;
        };
        let flags = about.file_attributes();
        if about.is_dir() || flags & HIDDEN != 0 || !is_picture(&file) {
            continue;
        }
        match flags & REMOTE {
            0 => album.files.push(file),
            _ => album.has_remote = true,
        }
    }
    album.files.sort_by(|a, b| by_name(a, b));
    Ok(album)
}

/// `files` を、`last` の次から順に、ひと回り分並べる。`last` は最後に来る。
///
/// `seed` があれば、混ぜた順にする。ファイルが増減しても、残りの順は変わらない。
pub fn after(mut files: Vec<PathBuf>, last: Option<&Path>, seed: Option<u64>) -> Vec<PathBuf> {
    let order = |a: &Path, b: &Path| match seed {
        Some(seed) => (mixed(seed, a), a).cmp(&(mixed(seed, b), b)),
        None => by_name(a, b),
    };
    files.sort_by(|a, b| order(a, b));
    if let Some(last) = last {
        let next = files.partition_point(|file| order(file, last) != Ordering::Greater);
        files.rotate_left(next);
    }
    files
}

fn mixed(seed: u64, file: &Path) -> u64 {
    let mut hasher = DefaultHasher::new();
    (seed, file).hash(&mut hasher);
    hasher.finish()
}

/// エクスプローラーと同じように、`2` を `10` より前に並べる。
fn by_name(a: &Path, b: &Path) -> Ordering {
    (pieces(a), a).cmp(&(pieces(b), b))
}

/// 名前を、数字の続く所と、ほかの所に分けたもの。
fn pieces(file: &Path) -> Vec<(u128, String)> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let name = name.to_lowercase();
    let mut pieces = Vec::new();
    let mut rest = name.as_str();
    while let Some(first) = rest.chars().next() {
        let is_number = first.is_ascii_digit();
        let end = rest.find(|letter: char| letter.is_ascii_digit() != is_number);
        let (piece, after) = rest.split_at(end.unwrap_or(rest.len()));
        pieces.push(match is_number {
            // 長すぎる数字は、どれも同じとみなし、名前の全体で比べる。
            true => (piece.parse().unwrap_or(u128::MAX - 1), String::new()),
            false => (u128::MAX, piece.to_owned()),
        });
        rest = after;
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    fn files(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn folder_gives_its_own_pictures_in_the_order_of_their_names() {
        let dir = TestDir::new("album");
        for name in ["絵10.png", "絵2.PNG", "絵1.jpg", "メモ.txt"] {
            fs::write(dir.path().join(name), "").unwrap();
        }
        fs::create_dir(dir.path().join("中.png")).unwrap();
        let album = read(dir.path()).unwrap();
        let names: Vec<_> = album
            .files
            .iter()
            .map(|file| file.file_name().unwrap())
            .collect();
        assert_eq!(names, ["絵1.jpg", "絵2.PNG", "絵10.png"]);
        assert!(read(&dir.path().join("ない")).is_err());
    }

    #[test]
    fn next_picture_follows_even_when_the_last_one_is_gone() {
        let all = files(&["1.png", "2.png", "3.png"]);
        let next = |last: &str| after(all.clone(), Some(Path::new(last)), None);
        assert_eq!(next("1.png"), files(&["2.png", "3.png", "1.png"]));
        assert_eq!(next("3.png"), files(&["1.png", "2.png", "3.png"]));
        assert_eq!(next("2a.png")[0], Path::new("3.png"));
        assert_eq!(after(all.clone(), None, None), all);
    }

    #[test]
    fn mixed_order_shows_every_picture_once_and_changes_with_the_seed() {
        let all: Vec<_> = (0..20)
            .map(|index| PathBuf::from(format!("{index}.png")))
            .collect();
        let walk = |seed| {
            let mut last: Option<PathBuf> = None;
            (0..all.len())
                .map(|_| {
                    let next = after(all.clone(), last.as_deref(), Some(seed)).remove(0);
                    last = Some(next.clone());
                    next
                })
                .collect::<Vec<_>>()
        };
        let mut seen = walk(1);
        assert_ne!(seen, walk(2));
        assert_ne!(seen, all);
        seen.sort_by(|a, b| by_name(a, b));
        assert_eq!(seen, all);
    }
}
