//! 日付と曜日の計算。

use crate::text;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    pub year: u16,
    /// 1 から数える。`day` も同じ。
    pub month: u8,
    pub day: u8,
}

impl Date {
    pub const fn new(year: u16, month: u8, day: u8) -> Self {
        Self { year, month, day }
    }

    /// 曜日。日曜を 0 とする。
    pub fn weekday(self) -> u8 {
        // 1月と2月を前の年の終わりに数えると、閏日が年の最後に来る。
        const SHIFT: [u16; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let year = self.year - u16::from(self.month < 3);
        let days = year + year / 4 - year / 100 + year / 400;
        let shift = SHIFT[usize::from(self.month - 1)];
        ((days + shift + u16::from(self.day)) % 7) as u8
    }

    /// 曜日の短い名前。日本語なら1文字。
    pub fn weekday_name(self) -> &'static str {
        text::date::weekdays()[usize::from(self.weekday())]
    }

    pub fn long_weekday_name(self) -> &'static str {
        text::date::long_weekdays()[usize::from(self.weekday())]
    }

    pub fn month_name(self) -> &'static str {
        text::date::months()[usize::from(self.month - 1)]
    }

    /// 「12/24」。
    pub fn short(self) -> String {
        let month = text::date::short_months()[usize::from(self.month - 1)];
        text::date::month_day(month, self.day)
    }

    /// 「12月24日（木）」。
    pub fn full(self) -> String {
        text::date::full(self.month_name(), self.day, self.weekday_name())
    }

    /// この月の日数。
    pub fn days_in_month(self) -> u8 {
        let is_leap = self.year.is_multiple_of(4)
            && (!self.year.is_multiple_of(100) || self.year.is_multiple_of(400));
        match self.month {
            2 if is_leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }

    pub fn next(self) -> Self {
        if self.day < self.days_in_month() {
            Self::new(self.year, self.month, self.day + 1)
        } else if self.month < 12 {
            Self::new(self.year, self.month + 1, 1)
        } else {
            Self::new(self.year + 1, 1, 1)
        }
    }

    pub fn previous(self) -> Self {
        if self.day > 1 {
            return Self::new(self.year, self.month, self.day - 1);
        }
        let last = if self.month > 1 {
            Self::new(self.year, self.month - 1, 1)
        } else {
            Self::new(self.year - 1, 12, 1)
        };
        Self::new(last.year, last.month, last.days_in_month())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekday_matches_known_days() {
        for ((year, month, day), weekday) in [
            ((1900, 1, 1), "月"),
            ((2000, 2, 29), "火"),
            ((2024, 2, 29), "木"),
            ((2024, 3, 1), "金"),
            ((2025, 12, 31), "水"),
            ((2026, 1, 1), "木"),
            ((2026, 12, 20), "日"),
            ((2100, 3, 1), "月"),
        ] {
            let date = Date::new(year, month, day);
            assert_eq!(date.weekday_name(), weekday, "{date:?}");
        }
    }

    #[test]
    fn leap_years_give_february_one_more_day() {
        for (year, days) in [(2023, 28), (2024, 29), (2000, 29), (2100, 28)] {
            assert_eq!(Date::new(year, 2, 1).days_in_month(), days, "{year}");
        }
        let days: u16 = (1..=12)
            .map(|month| u16::from(Date::new(2026, month, 1).days_in_month()))
            .sum();
        assert_eq!(days, 365);
    }

    /// 400 年で、日付と曜日の組み合わせが一巡する。
    #[test]
    fn days_follow_each_other_for_400_years() {
        let mut date = Date::new(1999, 12, 31);
        let mut days = 0;
        while date != Date::new(2399, 12, 31) {
            let next = date.next();
            assert_eq!(next.previous(), date);
            assert_eq!(next.weekday(), (date.weekday() + 1) % 7, "{next:?}");
            date = next;
            days += 1;
        }
        assert_eq!(days, 146_097);
    }
}
