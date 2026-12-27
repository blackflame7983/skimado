//! `timer` の設定。

use std::ops::RangeInclusive;

use toml::Spanned;

use super::{ConfigError, parse::Source};

/// `minutes` を省いたときに並べる分数。
const DEFAULT: [u32; 4] = [3, 5, 10, 25];
const RANGE: RangeInclusive<u32> = 1..=1440;

/// `minutes` を読む。空でなく、重複もない。
pub fn minutes(
    source: Source,
    minutes: Option<Spanned<Vec<Spanned<u32>>>>,
) -> Result<Vec<u32>, ConfigError> {
    let Some(minutes) = minutes else {
        return Ok(DEFAULT.to_vec());
    };
    if minutes.get_ref().is_empty() {
        return Err(source.error(
            minutes.span(),
            "minutes が空です。[3, 5, 10] のように、分数を1つ以上書いてください",
        ));
    }
    let mut found = Vec::new();
    for minute in minutes.into_inner() {
        let (at, minute) = (minute.span(), minute.into_inner());
        if !RANGE.contains(&minute) {
            let (min, max) = RANGE.into_inner();
            return Err(source.error(
                at,
                format!("minutes は {min} から {max} の分数で書いてください"),
            ));
        }
        if found.contains(&minute) {
            return Err(source.error(at, format!("minutes の {minute} が重複しています")));
        }
        found.push(minute);
    }
    Ok(found)
}
