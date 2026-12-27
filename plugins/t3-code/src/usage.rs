//! `t3 usage limits` に載っている、各製品の使用量の枠。

use std::{collections::HashSet, io};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use skimado_plugin::Usage;

use crate::threads::product;

#[derive(Deserialize)]
struct Answer {
    accounts: Vec<Account>,
}

#[derive(Deserialize)]
struct Account {
    driver: String,
    limits: Option<Limits>,
}

#[derive(Deserialize)]
struct Limits {
    windows: Vec<Window>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    used_percent: f32,
    window_duration_mins: Option<u32>,
    resets_at: Option<DateTime<Utc>>,
}

pub fn parse(text: &str) -> io::Result<Vec<Usage>> {
    let answer: Answer = serde_json::from_str(text)?;
    // 同じ長さの枠が続くのは、モデルごとの枠か、2つ目のアカウント。初めの、全体の枠だけを使う。
    let mut told = HashSet::new();
    let mut usage = Vec::new();
    for account in answer.accounts {
        let product = product(&account.driver);
        for window in account.limits.into_iter().flat_map(|limits| limits.windows) {
            let Some(minutes) = window.window_duration_mins else {
                continue;
            };
            if told.insert((product.to_owned(), minutes)) {
                usage.push(Usage {
                    product: product.into(),
                    minutes,
                    percent: window.used_percent.clamp(0., 100.),
                    resets_at: window
                        .resets_at
                        .and_then(|at| at.timestamp_millis().try_into().ok()),
                });
            }
        }
    }
    Ok(usage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_window_of_each_length_is_told() {
        let text = r#"{"cached":true,"accounts":[
            {"driver":"claudeAgent","email":"x","limits":{"checkedAt":"2026-12-24T09:00:00Z","windows":[
                {"id":"5h","usedPercent":10,"windowDurationMins":300,"resetsAt":"1970-01-01T00:00:01Z"},
                {"id":"week","usedPercent":20,"windowDurationMins":10080},
                {"id":"model","usedPercent":90,"windowDurationMins":10080},
                {"id":"odd","usedPercent":1}]}},
            {"driver":"cursor","limits":null}]}"#;
        let usage = parse(text).unwrap();
        let found: Vec<_> = usage
            .iter()
            .map(|usage| {
                (
                    &*usage.product,
                    usage.minutes,
                    usage.percent,
                    usage.resets_at,
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                ("claude", 300, 10., Some(1000)),
                ("claude", 10080, 20., None)
            ]
        );
        assert!(parse("{}").is_err());
    }
}
