//! `[weather]` の設定。天気を読む場所。

use std::fmt;

use toml::Spanned;
use toml_edit::{InlineTable, Value};

use super::{ConfigError, parse::Source, schema};

/// 天気を読む場所。座標は 0.01 度までなので、およそ 1 km の広さになる。
///
/// `Debug` に中身を出さない。住んでいる所がわかるものを、ログに残さないため。
#[derive(Clone, PartialEq, Eq)]
pub struct Spot {
    /// 画面に出す名前。
    pub name: String,
    /// 0.01 度を 1 とする。北と東が正。
    pub latitude: i32,
    pub longitude: i32,
}

impl fmt::Debug for Spot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Spot(..)")
    }
}

impl Spot {
    /// 度で表した座標から作る。細かい所は丸めて捨てる。地球の上になければ `None`。
    pub fn new(name: impl Into<String>, latitude: f64, longitude: f64) -> Option<Self> {
        let name = name.into().trim().to_owned();
        let is_on_earth = latitude.abs() <= 90. && longitude.abs() <= 180.;
        (is_on_earth && !name.is_empty()).then(|| Self {
            name,
            latitude: hundredths(latitude),
            longitude: hundredths(longitude),
        })
    }

    /// 緯度と経度。
    pub fn degrees(&self) -> [f64; 2] {
        [self.latitude, self.longitude].map(|side| f64::from(side) / 100.)
    }

    /// 設定ファイルに書く形。
    pub fn value(&self) -> Value {
        let [latitude, longitude] = self.degrees();
        let mut place = InlineTable::new();
        place.insert("name", self.name.as_str().into());
        place.insert("latitude", latitude.into());
        place.insert("longitude", longitude.into());
        place.into()
    }
}

/// 範囲は、呼ぶ前に確かめる。
fn hundredths(degrees: f64) -> i32 {
    (degrees * 100.).round() as i32
}

pub(super) fn spot(
    source: Source,
    raw: Option<Spanned<schema::Spot>>,
) -> Result<Option<Spot>, ConfigError> {
    let Some(raw) = raw else { return Ok(None) };
    let at = raw.span();
    let schema::Spot {
        name,
        latitude,
        longitude,
    } = raw.into_inner();
    match Spot::new(name, latitude, longitude) {
        Some(spot) => Ok(Some(spot)),
        None => Err(source.error(
            at,
            "place には、名前と、-90 から 90 までの latitude と、-180 から 180 までの longitude を書いてください",
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::config::{Change, change::tests::edited, parse};

    const PAGE: &str = "version = 1\n[[pages]]\nid = \"main\"\n";

    fn read(place: &str) -> Result<Option<Spot>, ConfigError> {
        let text = format!("{PAGE}[weather]\nplace = {place}\n");
        parse(&text, Path::new("")).map(|config| config.weather)
    }

    #[test]
    fn place_is_kept_only_to_about_a_kilometer() {
        let spot = read("{ name = \" 横浜市 \", latitude = 35.44778, longitude = 139.6425 }");
        let spot = spot.unwrap().unwrap();
        assert_eq!(
            (spot.name.as_str(), spot.degrees()),
            ("横浜市", [35.45, 139.64])
        );
        // 整数でも書ける。
        let round = read("{ name = \"x\", latitude = -35, longitude = 140 }");
        assert_eq!(round.unwrap().unwrap().degrees(), [-35., 140.]);
        assert_eq!(parse(PAGE, Path::new("")).unwrap().weather, None);
        assert_eq!(format!("{spot:?}"), "Spot(..)");
    }

    #[test]
    fn place_off_the_earth_or_without_a_name_is_refused() {
        for place in [
            "{ name = \"x\", latitude = 91, longitude = 0 }",
            "{ name = \"x\", latitude = 0, longitude = -180.5 }",
            "{ name = \"x\", latitude = nan, longitude = 0 }",
            "{ name = \" \", latitude = 0, longitude = 0 }",
        ] {
            let error = read(place).unwrap_err();
            assert_eq!(error.line(), Some(5), "{place}");
        }
        let missing = read("{ name = \"x\", latitude = 1 }").unwrap_err();
        assert!(missing.to_string().contains("longitude"), "{missing}");
    }

    #[test]
    fn chosen_place_is_written_and_read_back() {
        let tokyo = Spot::new("東京都", 35.6895, 139.69171).unwrap();
        let text = edited(PAGE, Change::Weather(tokyo.clone()));
        let line = "place = { name = \"東京都\", latitude = 35.69, longitude = 139.69 }";
        assert!(text.contains(&format!("[weather]\n{line}\n")), "{text}");
        assert_eq!(parse(&text, Path::new("")).unwrap().weather, Some(tokyo));
        let naha = Spot::new("那覇市", 26.21, 127.68).unwrap();
        let text = edited(&text, Change::Weather(naha.clone()));
        assert_eq!(text.matches("place").count(), 1);
        assert_eq!(parse(&text, Path::new("")).unwrap().weather, Some(naha));
    }
}
