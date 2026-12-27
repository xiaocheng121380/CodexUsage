use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quota {
    pub pools: Vec<Pool>,
    pub plan: Option<String>,
    pub at: DateTime<Utc>,
    pub reset_count: Option<u64>,
    #[serde(skip)]
    account: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct Pool {
    pub id: String,
    name: Option<String>,
    pub windows: Vec<Window>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    slot: &'static str,
    pub minutes: Option<i64>,
    pub remaining: Option<f64>,
    pub resets_at: Option<DateTime<Utc>>,
}

fn label(v: &Value) -> Option<String> {
    Some(v.as_str()?.trim())
        .filter(|s| !s.is_empty() && s.len() <= 128 && !s.contains(char::is_control))
        .map(str::to_owned)
}

fn pool(id: Option<&str>, v: &Value) -> Option<Pool> {
    let id = label(&v["limitId"])
        .or_else(|| label(&v["limit_id"]))
        .or_else(|| {
            id.filter(|s| !s.is_empty() && s.len() <= 128)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "codex".into());
    let name = label(&v["limitName"]).or_else(|| label(&v["limit_name"]));
    let mut windows = Vec::new();
    for slot in ["primary", "secondary"] {
        let w = &v[slot];
        if !w.is_object() {
            continue;
        }
        let field = |camel: &str, snake: &str| w.get(camel).unwrap_or(&w[snake]);
        let remaining = field("usedPercent", "used_percent")
            .as_f64()
            .filter(|n| (0.0..=100.0).contains(n))
            .map(|n| 100.0 - n);
        let minutes = field("windowDurationMins", "window_minutes")
            .as_i64()
            .filter(|&n| n > 0 && n <= 5_256_000);
        let resets_at = field("resetsAt", "resets_at")
            .as_i64()
            .filter(|&t| t > 0 && t < 253402300800)
            .and_then(|t| DateTime::from_timestamp(t, 0));
        windows.push(Window {
            slot,
            remaining,
            minutes,
            resets_at,
        });
    }
    (!windows.is_empty()).then_some(Pool { id, name, windows })
}

impl Quota {
    pub fn live(v: &Value, plan: Option<&str>) -> Option<Self> {
        let mut pools: Vec<_> = v["rateLimitsByLimitId"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(id, p)| pool(Some(id), p))
            .collect();
        if pools.is_empty() {
            pools.push(pool(None, &v["rateLimits"])?);
        }
        let plan = plan
            .filter(|s| !s.is_empty() && s.len() <= 64)
            .map(str::to_owned)
            .or_else(|| label(&v["rateLimits"]["planType"]));
        Some(Self {
            pools,
            plan,
            at: Utc::now(),
            reset_count: v["rateLimitResetCredits"]["availableCount"].as_u64(),
            account: label(&v["accountId"]),
        })
    }

    pub fn snapshot(at: DateTime<Utc>, v: &Value) -> Option<Self> {
        Some(Self {
            pools: vec![pool(None, v)?],
            plan: label(&v["plan_type"]),
            at,
            reset_count: None,
            account: None,
        })
    }

    pub fn low(&self) -> bool {
        self.pools
            .iter()
            .flat_map(|p| &p.windows)
            .any(|w| w.remaining.is_some_and(|r| r <= 10.0))
    }
}

type WindowKey = (String, &'static str, Option<i64>, Option<DateTime<Utc>>);

#[derive(Default)]
pub struct Alerts {
    account: Option<String>,
    low: HashSet<WindowKey>,
}

impl Alerts {
    pub fn update(&mut self, q: &Quota) -> bool {
        if self.account != q.account {
            self.low.clear();
            self.account.clone_from(&q.account);
        }
        let mut alert = false;
        for p in &q.pools {
            for w in &p.windows {
                let key = (p.id.clone(), w.slot, w.minutes, w.resets_at);
                self.low
                    .retain(|k| k.0 != p.id || k.1 != w.slot || k == &key);
                match w.remaining {
                    Some(n) if n <= 10. => {
                        alert |= self.low.insert(key);
                    }
                    Some(_) => {
                        self.low.remove(&key);
                    }
                    None => {}
                }
            }
        }
        alert
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn multiple_pools_and_no_identity_in_ui() {
        let v = json!({"accountId":"private","rateLimits":{"primary":{"usedPercent":1}},
            "rateLimitsByLimitId":{"a":{"primary":{"usedPercent":101,"windowDurationMins":10080}},
            "b":{"secondary":{"usedPercent":0}}},"rateLimitResetCredits":{"availableCount":0}});
        let q = Quota::live(&v, None).unwrap();
        assert_eq!(q.pools.len(), 2);
        assert_eq!(q.pools[0].windows[0].minutes, Some(10080));
        assert_eq!(q.pools[0].windows[0].remaining, None);
        assert_eq!(q.pools[1].windows[0].remaining, Some(100.));
        assert_eq!(q.reset_count, Some(0));
        assert!(!serde_json::to_string(&q).unwrap().contains("private"));
    }
    #[test]
    fn fallback_and_unknowns() {
        let q=Quota::live(&json!({"rateLimitsByLimitId":{},"rateLimits":{"primary":{"usedPercent":"12"},"secondary":{"usedPercent":-1}}}),None).unwrap();
        assert_eq!(q.reset_count, None);
        assert!(
            q.pools[0]
                .windows
                .iter()
                .all(|w| w.remaining.is_none() && w.resets_at.is_none())
        );
        let q = Quota::snapshot(
            Utc::now(),
            &json!({"primary":{"used_percent":96,"window_minutes":300}}),
        )
        .unwrap();
        assert!(q.low());
        assert_eq!(q.pools[0].windows[0].minutes, Some(300));
    }
    #[test]
    fn alert_rearms_on_recovery_new_window_and_account() {
        let mut a = Alerts::default();
        let mut q =
            Quota::live(&json!({"rateLimits":{"primary":{"usedPercent":90}}}), None).unwrap();
        assert!(a.update(&q));
        assert!(!a.update(&q));
        q.pools[0].windows[0].remaining = Some(11.);
        assert!(!a.update(&q));
        q.pools[0].windows[0].remaining = Some(7.);
        assert!(a.update(&q));
        q.account = Some("b".into());
        assert!(a.update(&q));
        q.pools[0].windows[0].resets_at = Some(Utc::now());
        assert!(a.update(&q));
    }
}
