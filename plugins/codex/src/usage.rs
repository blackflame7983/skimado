//! 使用量の枠。

use std::{collections::HashMap, io};

use serde::Deserialize;
use serde_json::Value;
use skimado_plugin::Usage;

use crate::server::Ask;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    rate_limits: Limits,
    /// モデルごとの枠があると、ここに並ぶ。
    #[serde(default)]
    rate_limits_by_limit_id: Option<HashMap<String, Limits>>,
}

#[derive(Deserialize)]
struct Limits {
    primary: Option<Window>,
    secondary: Option<Window>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    used_percent: f32,
    window_duration_mins: Option<u32>,
    /// 1970 年からの秒。
    resets_at: Option<u64>,
}

pub fn read(server: &mut impl Ask) -> io::Result<Vec<Usage>> {
    let answer = server.ask("account/rateLimits/read", Value::Null)?;
    Ok(usage(answer))
}

fn usage(mut answer: Answer) -> Vec<Usage> {
    let main = answer.rate_limits_by_limit_id.as_mut();
    let main = main.and_then(|limits| limits.remove("codex"));
    let limits = main.unwrap_or(answer.rate_limits);
    [limits.primary, limits.secondary]
        .into_iter()
        .flatten()
        .filter_map(|window| {
            Some(Usage {
                product: "codex".into(),
                minutes: window.window_duration_mins?,
                percent: window.used_percent.clamp(0., 100.),
                resets_at: window.resets_at.map(|at| at * 1000),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<(u32, f32, Option<u64>)> {
        let usage = usage(serde_json::from_str(text).unwrap());
        let found = usage
            .iter()
            .map(|usage| (usage.minutes, usage.percent, usage.resets_at));
        found.collect()
    }

    #[test]
    fn main_limits_are_told_and_not_those_of_a_model() {
        let main = r#"{"primary":{"usedPercent":12,"windowDurationMins":300,"resetsAt":7},
            "secondary":{"usedPercent":101,"windowDurationMins":10080,"resetsAt":null}}"#;
        let model = r#"{"primary":{"usedPercent":99,"windowDurationMins":300,"resetsAt":7},"secondary":null}"#;
        let expected = [(300, 12., Some(7000)), (10080, 100., None)];
        let both = format!(
            r#"{{"rateLimits":{model},"rateLimitsByLimitId":{{"codex":{main},"other":{model}}}}}"#
        );
        assert_eq!(found(&both), expected);
        let old = format!(r#"{{"rateLimits":{main},"rateLimitsByLimitId":null}}"#);
        assert_eq!(found(&old), expected);
    }

    #[test]
    fn window_without_a_length_is_left_out() {
        let text = r#"{"rateLimits":{"primary":{"usedPercent":1,"windowDurationMins":null,"resetsAt":null},"secondary":null}}"#;
        assert!(found(text).is_empty());
    }
}
