//! `orca account list --json` に載っている、各製品の使用量の枠。

use std::{collections::BTreeMap, io};

use serde::Deserialize;
use serde_json::Value;
use skimado_plugin::Usage;

#[derive(Deserialize)]
struct Answer {
    result: Accounts,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Accounts {
    /// 鍵は製品の名前。中の形は、製品ごとに少し違う。
    rate_limits: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    used_percent: f32,
    window_minutes: u32,
    resets_at: Option<u64>,
}

pub fn parse(text: &str) -> io::Result<Vec<Usage>> {
    let answer: Answer = serde_json::from_str(text)?;
    let limits = answer.result.rate_limits;
    Ok(limits
        .iter()
        .filter(|(_, limits)| limits.get("status").and_then(Value::as_str) == Some("ok"))
        .flat_map(|(product, limits)| {
            ["session", "weekly", "monthly"]
                .into_iter()
                // 使っていない枠は null。
                .filter_map(|name| Window::deserialize(limits.get(name)?).ok())
                .map(|window| Usage {
                    product: product.clone(),
                    minutes: window.window_minutes,
                    percent: window.used_percent.clamp(0., 100.),
                    resets_at: window.resets_at,
                })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_products_that_could_be_read_are_told() {
        let text = r#"{"result":{"claude":{},"rateLimits":{
            "claude":{"status":"ok","session":{"usedPercent":34,"windowMinutes":300,"resetsAt":7},
                "weekly":{"usedPercent":61.5,"windowMinutes":10080,"resetsAt":null},"monthly":null},
            "gemini":{"status":"unavailable","session":null},
            "odd":"text"}}}"#;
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
            [("claude", 300, 34., Some(7)), ("claude", 10080, 61.5, None)]
        );
        assert!(parse("{}").is_err());
    }
}
