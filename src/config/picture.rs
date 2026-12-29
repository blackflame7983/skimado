//! `picture` の設定。

use std::{
    fmt,
    ops::RangeInclusive,
    path::{Path, PathBuf},
};

use serde::Deserialize;
use toml::Spanned;

use super::{ConfigError, parse::Source};

/// `every` を省いたときの、次の画像に替えるまでの分数。
const DEFAULT_MINUTES: u32 = 10;
const RANGE: RangeInclusive<u32> = 1..=1440;

/// 画像として開くファイルの拡張子。Windows が開けないものは、読むときに飛ばす。
const EXTENSIONS: [&str; 13] = [
    "jpg", "jpeg", "jfif", "png", "webp", "bmp", "gif", "tif", "tiff", "heic", "heif", "avif",
    "svg",
];

/// 画像か、画像の入ったフォルダーと、その出し方。
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Picture {
    /// まだ選んでいなければ `None`。設定ファイルの場所が絶対パスなら、これも絶対パス。
    pub path: Option<PathBuf>,
    pub fit: Fit,
    /// フォルダーのとき、次の画像に替えるまでの分数。
    pub every: u32,
    /// フォルダーのとき、名前の順でなく、混ぜて出すか。
    pub shuffle: bool,
}

impl Picture {
    /// フォルダーを選んでいるか。ファイルに触れずに、名前だけで決める。
    pub fn is_folder(&self) -> bool {
        self.path.as_deref().is_some_and(|path| !is_picture(path))
    }
}

/// 好みや暮らしがわかるので、場所と名前はログに出さない。
impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Picture")
            .field("has_path", &self.path.is_some())
            .field("fit", &self.fit)
            .field("every", &self.every)
            .field("shuffle", &self.shuffle)
            .finish()
    }
}

/// タイルの大きさへの合わせ方。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    /// タイルを埋める。はみ出す分は切る。
    #[default]
    Cover,
    /// 全体を収める。
    Contain,
    /// もとの大きさのまま、模様のように並べる。
    Repeat,
}

impl Fit {
    /// 設定ファイルに書く名前。
    pub fn name(self) -> &'static str {
        match self {
            Self::Cover => "cover",
            Self::Contain => "contain",
            Self::Repeat => "repeat",
        }
    }
}

/// `path` が、拡張子から見て、画像か。
pub fn is_picture(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    extension.is_some_and(|extension| {
        let is = |known: &&str| extension.eq_ignore_ascii_case(known);
        EXTENSIONS.iter().any(is)
    })
}

pub fn picture(
    source: Source,
    path: Option<Spanned<String>>,
    fit: Option<Spanned<Fit>>,
    every: Option<Spanned<u32>>,
    shuffle: bool,
) -> Result<Picture, ConfigError> {
    if let Some(path) = path
        .as_ref()
        .filter(|path| path.get_ref().trim().is_empty())
    {
        return Err(source.error(
            path.span(),
            "path が空です。画像かフォルダーの場所を書くか、行ごと消してください",
        ));
    }
    if let Some(every) = every
        .as_ref()
        .filter(|every| !RANGE.contains(every.get_ref()))
    {
        let (min, max) = RANGE.into_inner();
        return Err(source.error(
            every.span(),
            format!("every は {min} から {max} の分数で書いてください"),
        ));
    }
    Ok(Picture {
        path: path.map(|path| source.dir.join(path.into_inner())),
        fit: fit.map(Spanned::into_inner).unwrap_or_default(),
        every: every.map_or(DEFAULT_MINUTES, Spanned::into_inner),
        shuffle,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_and_name_never_reach_the_log() {
        let picture = Picture {
            path: Some(r"C:\ないしょ\推し.png".into()),
            fit: Fit::Cover,
            every: 10,
            shuffle: false,
        };
        let shown = format!("{picture:?}");
        assert!(
            !shown.contains("ないしょ") && !shown.contains("推し"),
            "{shown}"
        );
        assert!(!picture.is_folder());
    }

    #[test]
    fn pictures_are_known_by_their_extension_in_any_case() {
        for name in ["a.PNG", "a.b.jpeg", "模様.svg"] {
            assert!(is_picture(Path::new(name)), "{name}");
        }
        for name in ["a.mp4", "png", "a", "a.png.txt", ".png"] {
            assert!(!is_picture(Path::new(name)), "{name}");
        }
    }
}
