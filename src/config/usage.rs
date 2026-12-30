//! `usage` の設定。

use crate::text;

use toml::Spanned;

use super::{ConfigError, parse::Source};

/// 使用量を出せる製品。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Product {
    Claude,
    Codex,
    Antigravity,
    Grok,
    Cursor,
}

impl Product {
    /// 設定画面に並べる順。
    pub const ALL: [Self; 5] = [
        Self::Claude,
        Self::Codex,
        Self::Antigravity,
        Self::Grok,
        Self::Cursor,
    ];

    /// 設定ファイルに書く名前。追加機能が知らせる名前も、これと同じ。
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::Grok => "grok",
            Self::Cursor => "cursor",
        }
    }
}

fn names() -> String {
    text::listed(&Product::ALL.map(Product::name))
}

/// `show` を読む。空でなく、重複もない。
pub fn products(
    source: Source,
    show: Option<Spanned<Vec<Spanned<String>>>>,
) -> Result<Vec<Product>, ConfigError> {
    let Some(show) = show else {
        return Ok(Product::ALL.to_vec());
    };
    if show.get_ref().is_empty() {
        return Err(source.error(show.span(), text::config::show_empty(names())));
    }
    let mut products = Vec::new();
    for name in show.into_inner() {
        let error = |message: String| source.error(name.span(), message);
        let name = name.get_ref();
        let mut all = Product::ALL.into_iter();
        let product = all
            .find(|product| product.name() == name)
            .ok_or_else(|| error(text::config::show_unknown(name, names())))?;
        if products.contains(&product) {
            return Err(error(text::config::show_twice(name)));
        }
        products.push(product);
    }
    Ok(products)
}
