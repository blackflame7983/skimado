//! 日本の祝日。通信せずに、法律の決まりから計算する。

use crate::{date::Date, text};

const MONDAY: u8 = 1;

/// `date` が休みなら、その名前。2022 年から 2099 年まで使える。
///
/// それより前は、祝日の名前と日が違う。それより後は、春分と秋分の式が合わなくなる。
pub fn name(date: Date) -> Option<&'static str> {
    if let Some(name) = own_name(date) {
        return Some(name);
    }
    // 祝日が日曜に当たると、そのあとの最初の、祝日でない日が休みになる。
    let mut last = date.previous();
    while own_name(last).is_some() {
        if last.weekday() == 0 {
            return Some(text::holidays::substitute());
        }
        last = last.previous();
    }
    let is_between = own_name(date.previous()).is_some() && own_name(date.next()).is_some();
    is_between.then_some(text::holidays::between())
}

/// `date` そのものが祝日なら、その名前。
fn own_name(date: Date) -> Option<&'static str> {
    let Date { year, month, day } = date;
    let is_monday = |week: u8| date.weekday() == MONDAY && day.div_ceil(7) == week;
    let name = match (month, day) {
        (1, 1) => text::holidays::new_year(),
        (1, _) if is_monday(2) => text::holidays::coming_of_age(),
        (2, 11) => text::holidays::foundation(),
        (2, 23) => text::holidays::emperor(),
        (3, _) if day == equinox(year, 20.8431) => text::holidays::vernal_equinox(),
        (4, 29) => text::holidays::showa(),
        (5, 3) => text::holidays::constitution(),
        (5, 4) => text::holidays::greenery(),
        (5, 5) => text::holidays::children(),
        (7, _) if is_monday(3) => text::holidays::marine(),
        (8, 11) => text::holidays::mountain(),
        (9, _) if is_monday(3) => text::holidays::aged(),
        (9, _) if day == equinox(year, 23.2488) => text::holidays::autumnal_equinox(),
        (10, _) if is_monday(2) => text::holidays::sports(),
        (11, 3) => text::holidays::culture(),
        (11, 23) => text::holidays::labor(),
        _ => return None,
    };
    Some(name)
}

/// 春分か秋分の日。`start` は、1980 年の値。1980 年から 2099 年まで使える。
///
/// 正式には、前の年の2月に国立天文台が発表する。
fn equinox(year: u16, start: f64) -> u8 {
    let years = year.saturating_sub(1980);
    (start + 0.242_194 * f64::from(years) - f64::from(years / 4)) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 内閣府の CSV に載っている、2022 年からの休みのすべて。`*` は、CSV で「休日」とだけある日。
    ///
    /// https://www8.cao.go.jp/chosei/shukujitsu/syukujitsu.csv（2026-12-20 に取得）
    #[test]
    fn holidays_match_the_list_of_the_cabinet_office() {
        for (year, expected) in [
            (
                2022,
                "1/1 1/10 2/11 2/23 3/21 4/29 5/3 5/4 5/5 7/18 8/11 9/19 9/23 10/10 11/3 11/23",
            ),
            (
                2023,
                "1/1 1/2* 1/9 2/11 2/23 3/21 4/29 5/3 5/4 5/5 7/17 8/11 9/18 9/23 10/9 11/3 11/23",
            ),
            (
                2024,
                "1/1 1/8 2/11 2/12* 2/23 3/20 4/29 5/3 5/4 5/5 5/6* 7/15 8/11 8/12* 9/16 9/22 9/23* 10/14 11/3 11/4* 11/23",
            ),
            (
                2025,
                "1/1 1/13 2/11 2/23 2/24* 3/20 4/29 5/3 5/4 5/5 5/6* 7/21 8/11 9/15 9/23 10/13 11/3 11/23 11/24*",
            ),
            (
                2026,
                "1/1 1/12 2/11 2/23 3/20 4/29 5/3 5/4 5/5 5/6* 7/20 8/11 9/21 9/22* 9/23 10/12 11/3 11/23",
            ),
            (
                2027,
                "1/1 1/11 2/11 2/23 3/21 3/22* 4/29 5/3 5/4 5/5 7/19 8/11 9/20 9/23 10/11 11/3 11/23",
            ),
        ] {
            let mut date = Date::new(year, 1, 1);
            let mut found = Vec::new();
            while date.year == year {
                if let Some(name) = name(date) {
                    let is_extra = ["振替休日", "国民の休日"].contains(&name);
                    let mark = if is_extra { "*" } else { "" };
                    found.push(format!("{}/{}{mark}", date.month, date.day));
                }
                date = date.next();
            }
            assert_eq!(found.join(" "), expected, "{year}");
        }
    }

    #[test]
    fn each_holiday_has_its_name() {
        for ((month, day), expected) in [
            ((1, 12), Some("成人の日")),
            ((3, 20), Some("春分の日")),
            ((5, 3), Some("憲法記念日")),
            ((5, 6), Some("振替休日")),
            ((9, 21), Some("敬老の日")),
            ((9, 22), Some("国民の休日")),
            ((9, 23), Some("秋分の日")),
            ((10, 12), Some("スポーツの日")),
            ((12, 20), None),
        ] {
            assert_eq!(name(Date::new(2026, month, day)), expected, "{month}/{day}");
        }
    }
}
