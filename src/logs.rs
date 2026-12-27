use crate::quota::Quota;
use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};
use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};
use walkdir::WalkDir;

const LINE_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Deserialize, Default, Serialize, Debug, PartialEq)]
pub struct Tokens {
    #[serde(rename(deserialize = "input_tokens"))]
    pub input: u64,
    #[serde(rename(deserialize = "cached_input_tokens"), default)]
    pub cached: u64,
    #[serde(rename(deserialize = "output_tokens"))]
    pub output: u64,
    #[serde(rename(deserialize = "total_tokens"))]
    pub total: u64,
}
impl Tokens {
    fn delta(self, old: Self) -> Self {
        if self.total < old.total {
            return self;
        }
        Self {
            input: self.input.saturating_sub(old.input),
            cached: self.cached.saturating_sub(old.cached),
            output: self.output.saturating_sub(old.output),
            total: self.total - old.total,
        }
    }
    pub fn add(&mut self, v: Self) {
        self.input = self.input.saturating_add(v.input);
        self.cached = self.cached.saturating_add(v.cached);
        self.output = self.output.saturating_add(v.output);
        self.total = self.total.saturating_add(v.total);
    }
}
#[derive(Clone, Serialize)]
pub struct Row {
    pub at: DateTime<Utc>,
    pub model: String,
    #[serde(flatten)]
    pub tokens: Tokens,
}
#[derive(Deserialize)]
struct Line<'a> {
    timestamp: &'a str,
    #[serde(rename = "type")]
    kind: &'a str,
    #[serde(borrow)]
    payload: &'a RawValue,
}
#[derive(Deserialize)]
struct Context {
    model: Option<String>,
}
#[derive(Deserialize)]
struct Modern {
    model: Option<String>,
    response_id: Option<String>,
    usage: Tokens,
}
#[derive(Deserialize)]
struct Legacy {
    #[serde(rename = "type")]
    kind: String,
    info: Option<Info>,
    rate_limits: Option<Value>,
}
#[derive(Deserialize)]
struct Info {
    total_token_usage: Option<Tokens>,
}

#[derive(Default)]
struct Parsed {
    model: Option<String>,
    modern: Vec<(Option<String>, Row)>,
    legacy: Vec<Row>,
    previous: Tokens,
    snapshot: Option<Quota>,
    bad: usize,
}

fn model(s: Option<String>) -> Option<String> {
    s.map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && s.len() <= 128 && !s.contains(char::is_control))
}

impl Parsed {
    fn parse(&mut self, line: &[u8], now: DateTime<Utc>) -> Option<()> {
        let v: Line = serde_json::from_slice(line).ok()?;
        let at = v.timestamp.parse::<DateTime<Utc>>().ok()?;
        if at > now + TimeDelta::minutes(1) {
            return None;
        }
        let raw = v.payload.get();
        match v.kind {
            "turn_context" => self.model = model(serde_json::from_str::<Context>(raw).ok()?.model),
            "token_usage_record" => {
                let m: Modern = serde_json::from_str(raw).ok()?;
                let model = model(m.model)
                    .or_else(|| self.model.clone())
                    .unwrap_or_else(|| "未知模型".into());
                let id = m
                    .response_id
                    .filter(|s| !s.trim().is_empty() && s.len() <= 512);
                self.modern.push((
                    id,
                    Row {
                        at,
                        model,
                        tokens: m.usage,
                    },
                ));
                self.legacy.clear();
            }
            "event_msg" => {
                let e: Legacy = serde_json::from_str(raw).ok()?;
                if e.kind != "token_count" {
                    return Some(());
                }
                if self.snapshot.as_ref().is_none_or(|s| s.at <= at)
                    && let Some(s) = e.rate_limits.and_then(|v| Quota::snapshot(at, &v))
                {
                    self.snapshot = Some(s);
                }
                if self.modern.is_empty()
                    && let Some(t) = e.info.and_then(|i| i.total_token_usage)
                {
                    let tokens = t.delta(self.previous);
                    self.previous = t;
                    if tokens.total > 0 {
                        self.legacy.push(Row {
                            at,
                            model: self.model.clone().unwrap_or_else(|| "未知模型".into()),
                            tokens,
                        });
                    }
                }
            }
            _ => (),
        }
        Some(())
    }
}

#[derive(Default)]
struct Tail {
    size: u64,
    offset: u64,
    mtime: Option<SystemTime>,
    fingerprint: u64,
    parsed: Parsed,
}

fn fingerprint(file: &mut File, pos: u64) -> io::Result<u64> {
    let mut bytes = [0; 512];
    let mut hash = DefaultHasher::new();
    for end in [pos.min(512), pos] {
        let n = end.min(512) as usize;
        file.seek(SeekFrom::Start(end - n as u64))?;
        file.read_exact(&mut bytes[..n])?;
        bytes[..n].hash(&mut hash);
    }
    Ok(hash.finish())
}

impl Tail {
    fn update(&mut self, path: &Path, now: DateTime<Utc>) -> io::Result<()> {
        let mut f = File::open(path)?;
        let meta = f.metadata()?;
        let (size, mtime) = (meta.len(), meta.modified().ok());
        if self.size == size && self.mtime == mtime {
            return Ok(());
        }
        if size <= self.size
            || (self.offset > 0 && fingerprint(&mut f, self.offset)? != self.fingerprint)
        {
            *self = Self::default();
        }
        f.seek(SeekFrom::Start(self.offset))?;
        // Only complete lines up to the initial file size belong to this scan.
        let mut input = BufReader::with_capacity(64 * 1024, (&mut f).take(size - self.offset));
        let mut buf = Vec::new();
        let patterns =
            ["token_usage_record", "token_count", "turn_context"].map(memchr::memmem::Finder::new);
        loop {
            buf.clear();
            let n = (&mut input).take(LINE_LIMIT).read_until(b'\n', &mut buf)?;
            if n == 0 {
                break;
            }
            if buf.last() != Some(&b'\n') {
                if n as u64 == LINE_LIMIT {
                    let mut skipped = 0;
                    let complete = loop {
                        let block = input.fill_buf()?;
                        if block.is_empty() {
                            break false;
                        }
                        let newline = memchr::memchr(b'\n', block);
                        let len = newline.map_or(block.len(), |i| i + 1);
                        input.consume(len);
                        skipped += len;
                        if newline.is_some() {
                            break true;
                        }
                    };
                    if !complete {
                        break;
                    }
                    self.offset += (n + skipped) as u64;
                    self.parsed.bad += 1;
                    continue;
                }
                break;
            }
            self.offset += n as u64;
            if (patterns.iter().any(|p| p.find(&buf).is_some())
                || !buf.starts_with(b"{")
                || !buf.trim_ascii_end().ends_with(b"}"))
                && self.parsed.parse(&buf, now).is_none()
            {
                self.parsed.bad += 1
            }
        }
        self.fingerprint = fingerprint(&mut f, self.offset)?;
        self.size = size;
        self.mtime = mtime;
        Ok(())
    }
}

#[derive(Default)]
pub struct Index {
    home: Option<PathBuf>,
    files: BTreeMap<PathBuf, Tail>,
}

#[derive(Default)]
pub struct Usage {
    pub rows: Vec<Row>,
    pub snapshot: Option<Quota>,
    pub unreadable: usize,
    pub bad: usize,
    pub partial: usize,
    pub scanned: Option<DateTime<Utc>>,
    pub missing_home: bool,
}

impl Index {
    pub fn scan(&mut self, home: Option<PathBuf>, now: DateTime<Utc>) -> Usage {
        let mut result = Usage {
            scanned: Some(now),
            ..Default::default()
        };
        if self.home != home {
            self.files.clear();
            self.home = home;
        }
        let Some(root) = self.home.as_ref().filter(|p| p.is_dir()) else {
            result.missing_home = true;
            return result;
        };
        let mut seen = HashSet::new();
        let cutoff = SystemTime::from(now - TimeDelta::days(31));
        for dir in ["sessions", "archived_sessions"] {
            let dir = root.join(dir);
            match dir.try_exists() {
                Ok(true) => {}
                Ok(false) => continue,
                Err(_) => {
                    result.unreadable += 1;
                    continue;
                }
            }
            for entry in WalkDir::new(dir)
                .follow_root_links(false)
                .follow_links(false)
            {
                let Ok(entry) = entry else {
                    result.unreadable += 1;
                    continue;
                };
                let p = entry.path();
                if !entry.file_type().is_file()
                    || p.extension()
                        .is_none_or(|e| !e.eq_ignore_ascii_case("jsonl"))
                {
                    continue;
                }
                if entry
                    .metadata()
                    .is_ok_and(|m| m.modified().is_ok_and(|t| t < cutoff))
                {
                    continue;
                }
                let tail = self.files.entry(p.to_owned()).or_default();
                if tail.update(p, now).is_err() {
                    result.unreadable += 1;
                    continue;
                }
                seen.insert(p.to_owned());
            }
        }
        self.files.retain(|p, _| seen.contains(p));
        let mut ids = HashSet::new();
        for f in self.files.values() {
            let p = &f.parsed;
            result.bad += p.bad;
            result.partial += usize::from(f.offset < f.size);
            if let Some(s) = &p.snapshot
                && result.snapshot.as_ref().is_none_or(|q| q.at < s.at)
            {
                result.snapshot = Some(s.clone());
            }
            for (id, r) in &p.modern {
                if id.as_ref().is_none_or(|s| ids.insert(s)) {
                    result.rows.push(r.clone())
                }
            }
            result.rows.extend(p.legacy.iter().cloned());
        }
        result.rows.sort_by_key(|r| r.at);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{fs, io::Write};
    fn line(kind: &str, p: Value) -> String {
        format!(
            "{}\n",
            json!({"type":kind,"timestamp":Utc::now(),"payload":p})
        )
    }
    fn tokens(n: u64) -> Value {
        json!({"input_tokens":n-1,"output_tokens":1,"total_tokens":n,"cached_input_tokens":1})
    }
    fn old(n: u64) -> String {
        line(
            "event_msg",
            json!({"type":"token_count","info":{"total_token_usage":tokens(n)},
            "rate_limits":{"primary":{"used_percent":20,"window_minutes":300}}}),
        )
    }
    fn modern(id: &str) -> String {
        line(
            "token_usage_record",
            json!({"response_id":id,"model":"new","usage":tokens(25)}),
        )
    }
    #[test]
    fn delta_partial_append_switch_and_truncate() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("sessions");
        fs::create_dir(&dir).unwrap();
        let f = dir.join("a.jsonl");
        let mut index = Index::default();
        let mut scan = || index.scan(Some(d.path().to_owned()), Utc::now());
        let record = modern("1");
        fs::write(
            &f,
            line("turn_context", json!({"model":"old"}))
                + &old(100)
                + &old(100)
                + &old(50)
                + &record[..10],
        )
        .unwrap();
        let a = scan();
        assert_eq!(a.rows.len(), 2);
        assert_eq!(a.rows[0].model, "old");
        assert_eq!(a.rows.iter().map(|r| r.tokens.total).sum::<u64>(), 150);
        assert_eq!(a.partial, 1);
        assert!(a.snapshot.is_some());
        fs::OpenOptions::new()
            .append(true)
            .open(&f)
            .unwrap()
            .write_all(&record.as_bytes()[10..])
            .unwrap();
        assert_eq!(scan().rows[0].model, "new");
        assert_eq!(scan().rows.len(), 1);
        fs::write(&f, old(10) + "bad\n").unwrap();
        let b = scan();
        assert_eq!(b.rows[0].tokens.total, 10);
        assert_eq!(b.bad, 1);
    }
    #[test]
    fn deterministic_cross_file_dedup_and_context() {
        let d = tempfile::tempdir().unwrap();
        for dir in ["sessions", "archived_sessions"] {
            let p = d.path().join(dir);
            fs::create_dir(&p).unwrap();
            fs::write(
                p.join("f.jsonl"),
                line("turn_context", json!({"model":"context"}))
                    + &modern("same")
                    + &line("token_usage_record", json!({"usage":tokens(5)})),
            )
            .unwrap();
        }
        let result = Index::default().scan(Some(d.path().to_owned()), Utc::now());
        assert_eq!(result.rows.len(), 3);
        assert_eq!(
            result.rows.iter().filter(|r| r.model == "context").count(),
            2
        );
    }
    #[test]
    fn ignores_oversized_line_recovers_and_resets_on_home_change() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("sessions");
        fs::create_dir(&dir).unwrap();
        let f = dir.join("huge.jsonl");
        let mut input = "x".repeat(LINE_LIMIT as usize + 1);
        input.push_str("\n{broken\n");
        input.push_str(&modern("ok"));
        fs::write(&f, input).unwrap();
        let mut index = Index::default();
        let a = index.scan(Some(d.path().to_owned()), Utc::now());
        assert_eq!((a.rows.len(), a.bad, a.partial), (1, 2, 0));
        let b = index.scan(None, Utc::now());
        assert!(b.rows.is_empty() && b.missing_home && index.files.is_empty());
    }
    #[test]
    fn snapshot_survives_mixed_format_and_changed_prefix() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("sessions");
        fs::create_dir(&dir).unwrap();
        let f = dir.join("f.jsonl");
        fs::write(&f, modern("first")).unwrap();
        let mut index = Index::default();
        let mut scan = || index.scan(Some(d.path().to_owned()), Utc::now());
        assert_eq!(scan().rows.len(), 1);
        fs::write(&f, modern("second") + &old(100)).unwrap();
        let a = scan();
        assert!(a.snapshot.is_some());
        assert_eq!((a.rows.len(), a.rows[0].tokens.total, a.bad), (1, 25, 0));
    }
}
