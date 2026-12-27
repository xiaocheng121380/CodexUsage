use crate::{
    logs::{Row, Tokens, Usage},
    quota::Window,
};
use chrono::{DateTime, Local, TimeDelta, TimeZone, Timelike};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Filter {
    pub days: u8,
    pub model: Option<String>,
}

impl Filter {
    pub fn valid(&self) -> bool {
        matches!(self.days, 1 | 7 | 30)
            && self
                .model
                .as_ref()
                .is_none_or(|s| !s.is_empty() && s.len() <= 128 && !s.contains(char::is_control))
    }
    fn bucket<T: TimeZone>(&self, at: DateTime<T>, now: &DateTime<T>) -> Option<usize> {
        if at > *now {
            return None;
        }
        let age = (now.date_naive() - at.date_naive()).num_days();
        if !(0..self.days as i64).contains(&age) {
            return None;
        }
        Some(if self.days == 1 {
            at.hour() as usize
        } else {
            self.days as usize - 1 - age as usize
        })
    }
    fn matches(&self, r: &Row) -> bool {
        self.model.as_ref().is_none_or(|m| *m == r.model)
    }
}

impl Usage {
    pub fn report(&self, f: &Filter) -> Value {
        let now = self
            .scanned
            .unwrap_or_else(chrono::Utc::now)
            .with_timezone(&Local);
        let mut totals = Tokens::default();
        let mut bins = vec![0u64; if f.days == 1 { 24 } else { f.days as usize }];
        let mut models = BTreeSet::new();
        let mut count = 0;
        let mut recent = Vec::new();
        for r in self.rows.iter().rev() {
            if let Some(bucket) = f.bucket(r.at.with_timezone(&Local), &now) {
                models.insert(&r.model);
                if !f.matches(r) {
                    continue;
                }
                totals.add(r.tokens);
                count += 1;
                bins[bucket] = bins[bucket].saturating_add(r.tokens.total);
                if recent.len() < 8 {
                    recent.push(r);
                }
            }
        }
        json!({"days":f.days,"at":self.scanned,"totals":totals,"bins":bins,"count":count,"models":models,
            "recent":recent,"unreadable":self.unreadable,"bad":self.bad,"partial":self.partial,"missingHome":self.missing_home})
    }
    pub fn window(&self, w: &Window) -> Option<Value> {
        let duration = TimeDelta::minutes(w.minutes?);
        let now = self.scanned?;
        let end = w.resets_at?;
        let start = end.checked_sub_signed(duration)?;
        if !(start..end).contains(&now) || self.unreadable > 0 || self.missing_home || self.bad > 0
        {
            return None;
        }
        let first = self.rows.first()?.at.max(now - TimeDelta::days(30));
        let total = |a, b| {
            if a < first {
                return None;
            }
            Some(
                self.rows
                    .iter()
                    .filter(|r| r.at >= a && r.at < b && r.at <= now)
                    .fold(0_u64, |acc, r| acc.saturating_add(r.tokens.total)),
            )
        };
        Some(
            json!({"current":total(start,end),"previous":total(start.checked_sub_signed(duration)?,start)}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Local, TimeZone};
    #[test]
    fn filter_local_calendar_and_model() {
        let now = Local.with_ymd_and_hms(2026, 12, 27, 1, 0, 0).unwrap();
        let at = now - TimeDelta::hours(1);
        let f = Filter {
            days: 1,
            model: None,
        };
        assert_eq!(f.bucket(at, &now), Some(0));
        assert_eq!(f.bucket(at - TimeDelta::seconds(1), &now), None);
        assert_eq!(f.bucket(now + TimeDelta::seconds(1), &now), None);
        let usage = Usage {
            scanned: Some(now.to_utc()),
            rows: vec![Row {
                at: at.to_utc(),
                model: "model-a".into(),
                tokens: Tokens {
                    input: 80,
                    cached: 70,
                    output: 20,
                    total: 100,
                },
            }],
            ..Default::default()
        };
        assert_eq!(usage.report(&f)["totals"]["total"], 100);
        let filtered = usage.report(&Filter {
            days: 7,
            model: Some("different".into()),
        });
        assert_eq!(filtered["count"], 0);
        assert_eq!(filtered["models"][0], "model-a");
        assert_eq!(usage.report(&f)["bins"][0], 100);
    }

    #[test]
    fn dst_repeated_hour_and_calendar_boundary() {
        let f = Filter {
            days: 1,
            model: None,
        };
        let now = DateTime::parse_from_rfc3339("2026-11-01T02:10:00-05:00").unwrap();
        for source in ["2026-11-01T01:10:00-04:00", "2026-11-01T01:10:00-05:00"] {
            assert_eq!(
                f.bucket(DateTime::parse_from_rfc3339(source).unwrap(), &now),
                Some(1)
            );
        }
        let f = Filter {
            days: 30,
            model: None,
        };
        let first = DateTime::parse_from_rfc3339("2026-10-03T00:00:00-04:00").unwrap();
        assert_eq!(f.bucket(first, &now), Some(0));
        assert_eq!(f.bucket(first - TimeDelta::seconds(1), &now), None);
    }

    #[test]
    fn half_open_quota_windows_require_coverage() {
        let now = chrono::Utc::now();
        let q = crate::quota::Quota::live(
            &json!({"rateLimits":{"primary":{
                "windowDurationMins":300,"resetsAt":(now+TimeDelta::hours(1)).timestamp()
            }}}),
            None,
        )
        .unwrap();
        let w = &q.pools[0].windows[0];
        let start = w.resets_at.unwrap() - TimeDelta::hours(5);
        let mut u = Usage {
            scanned: Some(now),
            ..Default::default()
        };
        for at in [
            start - TimeDelta::hours(5),
            start - TimeDelta::seconds(1),
            start,
            now,
        ] {
            u.rows.push(Row {
                at,
                model: String::new(),
                tokens: Tokens {
                    total: 1,
                    ..Default::default()
                },
            });
        }
        assert_eq!(u.window(w).unwrap(), json!({"previous":2,"current":2}));
        u.rows.remove(0);
        assert_eq!(u.window(w).unwrap(), json!({"previous":null,"current":2}));
        u.unreadable = 1;
        assert!(u.window(w).is_none());
    }
}
