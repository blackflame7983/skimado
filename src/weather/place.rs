//! 天気を読む場所を、地名から探す。通信は、渡された関数に任せる。

use serde::Deserialize;

use crate::config::Spot;

/// 一度に見せる数。
const SHOWN: usize = 6;

/// 都道府県庁のある市と、その都道府県、緯度と経度。
///
/// Open-Meteo の検索では、富山や高知のように、日本語で出ないものがある。
const CAPITALS: [(&str, &str, f64, f64); 47] = [
    ("札幌市", "北海道", 43.06, 141.35),
    ("青森市", "青森県", 40.82, 140.74),
    ("盛岡市", "岩手県", 39.70, 141.15),
    ("仙台市", "宮城県", 38.27, 140.87),
    ("秋田市", "秋田県", 39.72, 140.10),
    ("山形市", "山形県", 38.24, 140.36),
    ("福島市", "福島県", 37.75, 140.47),
    ("水戸市", "茨城県", 36.37, 140.47),
    ("宇都宮市", "栃木県", 36.56, 139.88),
    ("前橋市", "群馬県", 36.39, 139.06),
    ("さいたま市", "埼玉県", 35.86, 139.65),
    ("千葉市", "千葉県", 35.61, 140.12),
    ("東京都", "東京都", 35.69, 139.69),
    ("横浜市", "神奈川県", 35.45, 139.64),
    ("新潟市", "新潟県", 37.90, 139.02),
    ("富山市", "富山県", 36.70, 137.21),
    ("金沢市", "石川県", 36.59, 136.63),
    ("福井市", "福井県", 36.07, 136.22),
    ("甲府市", "山梨県", 35.66, 138.57),
    ("長野市", "長野県", 36.65, 138.18),
    ("岐阜市", "岐阜県", 35.39, 136.72),
    ("静岡市", "静岡県", 34.98, 138.38),
    ("名古屋市", "愛知県", 35.18, 136.91),
    ("津市", "三重県", 34.73, 136.51),
    ("大津市", "滋賀県", 35.00, 135.87),
    ("京都市", "京都府", 35.02, 135.76),
    ("大阪市", "大阪府", 34.69, 135.52),
    ("神戸市", "兵庫県", 34.69, 135.18),
    ("奈良市", "奈良県", 34.69, 135.83),
    ("和歌山市", "和歌山県", 34.23, 135.17),
    ("鳥取市", "鳥取県", 35.50, 134.24),
    ("松江市", "島根県", 35.47, 133.05),
    ("岡山市", "岡山県", 34.66, 133.93),
    ("広島市", "広島県", 34.40, 132.46),
    ("山口市", "山口県", 34.19, 131.47),
    ("徳島市", "徳島県", 34.07, 134.56),
    ("高松市", "香川県", 34.34, 134.04),
    ("松山市", "愛媛県", 33.84, 132.77),
    ("高知市", "高知県", 33.56, 133.53),
    ("福岡市", "福岡県", 33.59, 130.40),
    ("佐賀市", "佐賀県", 33.25, 130.30),
    ("長崎市", "長崎県", 32.75, 129.88),
    ("熊本市", "熊本県", 32.79, 130.74),
    ("大分市", "大分県", 33.24, 131.61),
    ("宮崎市", "宮崎県", 31.91, 131.42),
    ("鹿児島市", "鹿児島県", 31.56, 130.56),
    ("那覇市", "沖縄県", 26.21, 127.68),
];

/// 見つけた場所。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub spot: Spot,
    /// 同じ名前のものを見分ける、都道府県や国。
    pub region: String,
}

/// `query` に合う、都道府県庁のある市。都道府県の名前でも探せる。
fn capitals(query: &str) -> impl Iterator<Item = Found> {
    let is_in = move |name: &str| name.starts_with(query);
    let capitals = CAPITALS.iter();
    capitals
        .filter(move |(name, region, ..)| is_in(name) || is_in(region))
        .filter_map(|&(name, region, latitude, longitude)| {
            Some(Found {
                spot: Spot::new(name, latitude, longitude)?,
                region: region.into(),
            })
        })
}

/// `query` を探す。`fetch` は、URL の本文を取ってくる。
///
/// 1つも取ってこられなければ、手元の一覧で見つけたものと、その理由を返す。
pub fn search<E>(
    query: &str,
    fetch: impl Fn(&str) -> Result<String, E>,
) -> (Vec<Found>, Option<E>) {
    let mut found: Vec<_> = capitals(query).collect();
    let mut problem = None;
    let mut others = Vec::new();
    let [first, second] = spellings(query);
    for group in [first, second] {
        for name in group {
            match fetch(&url(&name)) {
                Ok(body) => others.extend(read(&body)),
                Err(error) => {
                    problem = Some(error);
                    break;
                }
            }
        }
        if !others.is_empty() || problem.is_some() {
            break;
        }
    }
    // 大きな町から並べる。
    others.sort_by_key(|&(people, _)| std::cmp::Reverse(people));
    for (_, place) in others {
        if !found.iter().any(|known| is_same(known, &place)) {
            found.push(place);
        }
    }
    found.truncate(SHOWN);
    (found, problem)
}

/// 同じ町か、並べても見分けられない町か。手元の一覧と Open-Meteo では、座標が少し違う。
fn is_same(a: &Found, b: &Found) -> bool {
    let near = |a: i32, b: i32| (a - b).abs() <= 20;
    let is_near =
        near(a.spot.latitude, b.spot.latitude) && near(a.spot.longitude, b.spot.longitude);
    a.spot.name == b.spot.name && (a.region == b.region || is_near)
}

/// 探す書き方。前の組で見つからなければ、後ろの組で探す。
///
/// 検索は、「横浜」では「横浜市」が、「世田谷区」では「世田谷」が出ない。
fn spellings(query: &str) -> [Vec<String>; 2] {
    const ENDS: [char; 5] = ['市', '区', '町', '村', '都'];
    let own = query.to_owned();
    if query.is_ascii() {
        return [vec![own], Vec::new()];
    }
    match query.strip_suffix(ENDS) {
        Some(stem) if !stem.is_empty() => [vec![own], vec![stem.to_owned()]],
        _ => {
            let with = |end| format!("{query}{end}");
            [vec![own, with('市')], ['町', '村'].map(with).into()]
        }
    }
}

fn url(name: &str) -> String {
    let mut encoded = String::new();
    for byte in name.bytes() {
        match byte.is_ascii_alphanumeric() {
            true => encoded.push(byte.into()),
            false => encoded += &format!("%{byte:02X}"),
        }
    }
    format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={encoded}&count=10&language=ja&format=json"
    )
}

#[derive(Deserialize)]
struct Answer {
    /// 見つからなければ、項目ごとない。
    #[serde(default)]
    results: Vec<Place>,
}

#[derive(Deserialize)]
struct Place {
    name: String,
    latitude: f64,
    longitude: f64,
    #[serde(default)]
    feature_code: String,
    #[serde(default)]
    population: u64,
    admin1: Option<String>,
    admin2: Option<String>,
    country: Option<String>,
    country_code: Option<String>,
}

/// 応答の中の町と、その人口。公園や山は除く。読めない応答なら、何も見つからなかったとみなす。
fn read(body: &str) -> Vec<(u64, Found)> {
    let answer = serde_json::from_str(body).unwrap_or(Answer {
        results: Vec::new(),
    });
    let places = answer.results.into_iter();
    let places = places.filter(|place| place.feature_code.starts_with("PPL"));
    let found = places.filter_map(|place| {
        let spot = Spot::new(&*place.name, place.latitude, place.longitude)?;
        let is_abroad = place.country_code.as_deref() != Some("JP");
        // 市の中の町は、市の名前がないと見分けられない。
        let city = place
            .admin2
            .filter(|city| !is_abroad && *city != place.name);
        let country = place.country.filter(|_| is_abroad);
        let region: Vec<_> = [country, place.admin1, city]
            .into_iter()
            .flatten()
            .collect();
        let region = region.join(" ");
        Some((place.population, Found { spot, region }))
    });
    found.collect()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const EMPTY: &str = r#"{"generationtime_ms":0.5}"#;
    const YOKOHAMA: &str = r#"{"results":[
        {"name":"横浜","latitude":41.08333,"longitude":141.25,"feature_code":"PPL","population":4412,
         "country_code":"JP","country":"日本","admin1":"青森県","admin2":"上北郡"},
        {"name":"横浜公園","latitude":35.4,"longitude":139.6,"feature_code":"PRK","country_code":"JP"}]}"#;
    const YOKOHAMA_CITY: &str = r#"{"results":[
        {"name":"横浜市","latitude":35.43333,"longitude":139.65,"feature_code":"PPLA","population":3777491,
         "country_code":"JP","country":"日本","admin1":"神奈川県","admin2":"横浜市"}]}"#;

    /// `query` を探した結果と、聞いた名前。
    fn ask(query: &str, answers: &[(&str, &str)]) -> (Vec<String>, Vec<String>) {
        let asked = RefCell::new(Vec::new());
        let (found, problem) = search(query, |url: &str| {
            let known = answers.iter().find(|(name, _)| self::url(name) == url);
            asked.borrow_mut().push(url.to_owned());
            Ok::<_, ()>(known.map_or(EMPTY, |(_, body)| body).to_owned())
        });
        assert_eq!(problem, None);
        let found = found.iter();
        let found = found.map(|found| format!("{}／{}", found.spot.name, found.region));
        (found.collect(), asked.into_inner())
    }

    #[test]
    fn big_city_comes_before_a_town_of_the_same_name() {
        let answers = [("横浜", YOKOHAMA), ("横浜市", YOKOHAMA_CITY)];
        let (found, asked) = ask("横浜", &answers);
        assert_eq!(found, ["横浜市／神奈川県", "横浜／青森県 上北郡"]);
        assert_eq!(asked.len(), 2);
        assert!(
            asked[0].contains("name=%E6%A8%AA%E6%B5%9C&"),
            "{}",
            asked[0]
        );
    }

    #[test]
    fn capital_is_found_even_when_the_search_does_not_know_it() {
        assert_eq!(ask("高知", &[]).0, ["高知市／高知県"]);
        assert_eq!(ask("愛知", &[]).0, ["名古屋市／愛知県"]);
        let (found, problem) = search("富山", |_| Err::<String, _>("つながらない"));
        assert_eq!(found.len(), 1);
        assert_eq!(problem, Some("つながらない"));
        for (index, (name, region, latitude, longitude)) in CAPITALS.iter().enumerate() {
            let is_japan = (24. ..46.).contains(latitude) && (122. ..146.).contains(longitude);
            assert!(is_japan, "{name}");
            let others = &CAPITALS[..index];
            assert!(
                others
                    .iter()
                    .all(|other| other.0 != *name && other.1 != *region)
            );
        }
    }

    #[test]
    fn other_spellings_are_tried_only_when_nothing_is_found() {
        assert_eq!(
            spellings("箱根"),
            [vec!["箱根", "箱根市"], vec!["箱根町", "箱根村"]]
        );
        assert_eq!(spellings("世田谷区"), [vec!["世田谷区"], vec!["世田谷"]]);
        assert_eq!(spellings("London"), [vec!["London"], vec![]]);
        assert_eq!(ask("箱根", &[]).1.len(), 4);
        assert_eq!(ask("London", &[]).1.len(), 1);
    }

    #[test]
    fn town_abroad_is_told_with_its_country() {
        let london = r#"{"results":[{"name":"ロンドン","latitude":51.5,"longitude":-0.12,
            "feature_code":"PPLC","country_code":"GB","country":"イギリス","admin1":"イングランド"}]}"#;
        let (found, _) = ask("London", &[("London", london)]);
        assert_eq!(found, ["ロンドン／イギリス イングランド"]);
        assert!(read("壊れた応答").is_empty());
    }
}
