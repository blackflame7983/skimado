//! 今の日時と、Windows で選んだ書き方。

use std::time::Duration;

use windows::{
    Win32::{
        Globalization::{
            GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK, LOCALE_RETURN_NUMBER, LOCALE_SSHORTTIME,
        },
        System::SystemInformation::GetLocalTime,
    },
    core::PCWSTR,
};

use crate::date::Date;

/// 利用者の地域の、今の日時と書き方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub date: Date,
    /// 0 から 23。
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub style: HourStyle,
    /// 週の始まりの曜日。日曜を 0 とする。
    pub week_start: u8,
}

/// 時の書き方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HourStyle {
    /// 午前と午後に分けて、12 時間で書く。
    pub halves: bool,
    /// 1桁の時の前に、0 を付ける。
    pub padded: bool,
}

/// 今の日時と、次の秒に変わるまでの時間。
///
/// 書き方も毎回読むので、Windows の設定を変えると、次に読んだときに変わる。
pub fn now() -> (LocalTime, Duration) {
    // SAFETY: 引数のない関数で、今の時刻を値で返す。
    let now = unsafe { GetLocalTime() };
    let time = LocalTime {
        date: Date::new(now.wYear, now.wMonth as u8, now.wDay as u8),
        hour: now.wHour as u8,
        minute: now.wMinute as u8,
        second: now.wSecond as u8,
        style: hour_style(&time_pattern()),
        week_start: week_start(),
    };
    let left = 1000_u16.saturating_sub(now.wMilliseconds);
    (time, Duration::from_millis(left.into()))
}

/// Windows の「短い形式の時刻」。`H:mm` や `tt h:mm` のような形。読めなければ、空。
fn time_pattern() -> String {
    let mut buffer = [0; 80];
    // SAFETY: null は、今の利用者の設定を表す。書き込む長さは、スライスの長さまで。
    let length = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_SSHORTTIME, Some(&mut buffer)) };
    // 長さは、終わりの NUL を含む。
    let length = usize::try_from(length).unwrap_or(0).saturating_sub(1);
    String::from_utf16_lossy(&buffer[..length])
}

fn hour_style(pattern: &str) -> HourStyle {
    // ' ' で囲んだ所は、そのまま出す文字なので、`h` があっても時ではない。
    let hours: String = pattern
        .split('\'')
        .step_by(2)
        .flat_map(str::chars)
        .filter(|letter| matches!(letter, 'H' | 'h'))
        .collect();
    HourStyle {
        halves: hours.starts_with('h'),
        padded: hours.len() > 1,
    }
}

/// 読めなければ、日曜。
fn week_start() -> u8 {
    let mut value = [0; 2];
    let kind = LOCALE_IFIRSTDAYOFWEEK | LOCALE_RETURN_NUMBER;
    // SAFETY: null は、今の利用者の設定を表す。LOCALE_RETURN_NUMBER を付けると、2文字分の場所に
    // u32 を書く。
    if unsafe { GetLocaleInfoEx(PCWSTR::null(), kind, Some(&mut value)) } == 0 {
        return 0;
    }
    from_monday(value[0])
}

/// 月曜を 0 とする番号を、日曜を 0 とする番号に変える。
fn from_monday(day: u16) -> u8 {
    ((day + 1) % 7) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hour_style_follows_the_pattern_of_windows() {
        for (pattern, halves, padded) in [
            ("H:mm", false, false),
            ("HH:mm", false, true),
            ("h:mm tt", true, false),
            ("tt hh:mm", true, true),
            ("HH 'h' mm", false, true),
            ("H'時'mm'分'", false, false),
            ("'h' H:mm", false, false),
            ("", false, false),
        ] {
            assert_eq!(
                hour_style(pattern),
                HourStyle { halves, padded },
                "{pattern}"
            );
        }
    }

    #[test]
    fn week_starts_on_the_day_chosen_in_windows() {
        assert_eq!([0, 5, 6].map(from_monday), [1, 6, 0]);
    }

    #[test]
    fn now_is_a_real_moment_and_the_next_second_comes_within_a_second() {
        let (time, left) = now();
        // SAFETY: 引数のない関数で、今の時刻を値で返す。
        let weekday = unsafe { GetLocalTime() }.wDayOfWeek;
        assert_eq!(u16::from(time.date.weekday()), weekday);
        assert!((1..=12).contains(&time.date.month) && (1..=31).contains(&time.date.day));
        assert!(time.hour < 24 && time.minute < 60 && time.week_start < 7);
        // うるう秒の間は 60 になる。
        assert!(time.second <= 60);
        assert!(
            !left.is_zero() && left <= Duration::from_secs(1),
            "{left:?}"
        );
        assert!(time_pattern().contains("mm"), "{}", time_pattern());
    }
}
