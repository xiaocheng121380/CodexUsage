use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Default, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub theme: Theme,
    pub auto_refresh: bool,
    pub home: Option<PathBuf>,
    pub cli: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            auto_refresh: true,
            home: None,
            cli: None,
        }
    }
}

pub fn data_dir() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("CodexUsage").join("Desktop"))
}

pub fn atomic_write(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let mut tmp =
        tempfile::NamedTempFile::new_in(path.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?;
    tmp.write_all(contents)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

impl Settings {
    pub fn load(dir: &Path) -> (Self, bool) {
        let path = dir.join("settings.json");
        match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(s) => (s, false),
                Err(_) => (Self::default(), true),
            },
            Err(e) => (Self::default(), e.kind() != std::io::ErrorKind::NotFound),
        }
    }
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        atomic_write(
            &dir.join("settings.json"),
            &serde_json::to_vec_pretty(self)?,
        )
    }
    pub fn home(&self) -> Option<PathBuf> {
        self.home
            .clone()
            .or_else(|| {
                env::var_os("CODEX_HOME")
                    .filter(|p| !p.is_empty())
                    .map(PathBuf::from)
            })
            .or_else(|| env::home_dir().map(|p| p.join(".codex")))
            .filter(|p| p.is_absolute())
    }
    pub fn cli(&self) -> Option<PathBuf> {
        if let Some(p) = &self.cli {
            return Some(p.clone());
        }
        for dir in
            env::split_paths(&env::var_os("PATH").unwrap_or_default()).filter(|d| d.is_absolute())
        {
            for suffix in [
                r"codex.exe",
                r"node_modules\@openai\codex\node_modules\@openai\codex-win32-x64\vendor\x86_64-pc-windows-msvc\bin\codex.exe",
            ] {
                let path = dir.join(suffix);
                if path.is_file() {
                    return Some(path);
                }
            }
        }
        let base = PathBuf::from(env::var_os("LOCALAPPDATA")?);
        let installer = base.join(r"Programs\OpenAI\Codex\bin\codex.exe");
        if installer.is_file() {
            return Some(installer);
        }
        let mut candidates = fs::read_dir(base.join(r"OpenAI\Codex\bin"))
            .ok()?
            .flatten()
            .map(|e| e.path().join("codex.exe"))
            .filter(|p| p.is_file());
        let candidate = candidates.next()?;
        candidates.next().is_none().then_some(candidate)
    }
}

pub fn valid_cli(p: &Path) -> bool {
    p.is_absolute()
        && p.is_file()
        && p.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("codex.exe"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn save_and_corrupt() {
        let d = tempfile::tempdir().unwrap();
        let s = Settings {
            auto_refresh: false,
            ..Default::default()
        };
        s.save(d.path()).unwrap();
        assert!(!Settings::load(d.path()).0.auto_refresh);
        fs::write(d.path().join("settings.json"), "bad").unwrap();
        assert!(Settings::load(d.path()).1);
    }
}
