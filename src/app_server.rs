use crate::{
    quota::Quota,
    store::{Settings, valid_cli},
};
use serde_json::{Value, json};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};
use windows_sys::Win32::System::{JobObjects::*, Threading::CREATE_NO_WINDOW};

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Failure {
    MissingCli,
    MissingHome,
    Launch,
    Transport,
    Protocol,
    Unsupported,
    Timeout,
    NotLoggedIn,
    NonChat,
    Throttled,
    Rpc,
}
impl Failure {
    pub fn message(self) -> &'static str {
        match self {
            Self::MissingCli => "未找到 codex.exe，请在设置中选择 Codex CLI。",
            Self::MissingHome => "找不到 Codex 数据目录，请检查设置。",
            Self::Launch => "无法启动 Codex CLI，请检查文件与运行权限。",
            Self::Transport => "Codex 服务连接已断开，请刷新重试。",
            Self::Protocol => "未收到有效的额度数据，请检查 Codex CLI 版本。",
            Self::Unsupported => "当前 Codex CLI 不支持额度查询，请更新。",
            Self::Timeout => "查询超时，请检查网络后刷新。",
            Self::NotLoggedIn => "未登录，请先在 Codex 中登录。",
            Self::NonChat => "当前登录方式不提供 ChatGPT 套餐额度，仍可查看本机用量。",
            Self::Throttled => "请求过于频繁，请稍后刷新。",
            Self::Rpc => "无法读取账户额度，请检查 Codex 登录状态和网络。",
        }
    }
    pub fn allow_snapshot(self) -> bool {
        !matches!(self, Self::NonChat | Self::NotLoggedIn)
    }
}
type Result<T> = std::result::Result<T, Failure>;

struct Rpc<R, W> {
    read: R,
    write: W,
    next: u64,
}
impl<R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin> Rpc<R, W> {
    async fn send(&mut self, v: Value) -> Result<()> {
        let mut bytes = serde_json::to_vec(&v).map_err(|_| Failure::Protocol)?;
        bytes.push(b'\n');
        self.write
            .write_all(&bytes)
            .await
            .map_err(|_| Failure::Transport)?;
        self.write.flush().await.map_err(|_| Failure::Transport)
    }
    async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next += 1;
        self.send(json!({"id":self.next,"method":method,"params":params}))
            .await?;
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let n = (&mut self.read)
                .take(8 * 1024 * 1024)
                .read_until(b'\n', &mut buf)
                .await
                .map_err(|_| Failure::Transport)?;
            if n == 0 {
                return Err(Failure::Transport);
            }
            if buf.last() != Some(&b'\n') {
                return Err(Failure::Protocol);
            }
            let mut v: Value = serde_json::from_slice(&buf).map_err(|_| Failure::Protocol)?;
            if v.get("method").is_some() {
                if v.get("id").is_some() {
                    self.send(json!({"id":v["id"],"error":{"code":-32601,"message":"Method not supported"}})).await?;
                }
                continue;
            }
            if v["id"].as_u64() != Some(self.next) {
                continue;
            }
            if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
                return Err(match e["code"].as_i64() {
                    Some(-32601) => Failure::Unsupported,
                    Some(-32001 | 429) => Failure::Throttled,
                    Some(-32600 | 401) => Failure::NotLoggedIn,
                    _ => Failure::Rpc,
                });
            }
            return v
                .get_mut("result")
                .map(Value::take)
                .ok_or(Failure::Protocol);
        }
    }
    async fn initialize(&mut self) -> Result<Option<String>> {
        let v=self.call("initialize",json!({"clientInfo":{"name":"codex_usage","title":"CodexUsage","version":env!("CARGO_PKG_VERSION")}})).await?;
        self.send(json!({"method":"initialized","params":{}}))
            .await?;
        Ok(v["userAgent"]
            .as_str()
            .and_then(|s| s.split_once('/')?.1.split_whitespace().next())
            .filter(|s| {
                s.starts_with(|c: char| c.is_ascii_digit())
                    && s.len() < 50
                    && s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c))
            })
            .map(String::from))
    }
    async fn quota(&mut self) -> Result<Quota> {
        let v = self
            .call("account/read", json!({"refreshToken":false}))
            .await?;
        match v.pointer("/account/type").and_then(Value::as_str) {
            Some("chatgpt") => (),
            Some(_) => return Err(Failure::NonChat),
            None if v.get("account").is_some_and(Value::is_null) => {
                return Err(Failure::NotLoggedIn);
            }
            None => return Err(Failure::Protocol),
        }
        let limits = self.call("account/rateLimits/read", json!({})).await?;
        Quota::live(
            &limits,
            v.pointer("/account/planType").and_then(Value::as_str),
        )
        .ok_or(Failure::Protocol)
    }
}

// A non-inheritable job makes closing the monitor terminate the CLI and its descendants.
fn job(child: &Child) -> Result<OwnedHandle> {
    let process = child.raw_handle().ok_or(Failure::Launch)?;
    // SAFETY: the process is alive and owned by child. The job handle is wrapped once
    // and the extended information buffer stays valid throughout the synchronous call.
    unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() {
            return Err(Failure::Launch);
        }
        let handle = OwnedHandle::from_raw_handle(raw);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            handle.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of_val(&info) as u32,
        ) == 0
            || AssignProcessToJobObject(raw, process) == 0
        {
            return Err(Failure::Launch);
        }
        Ok(handle)
    }
}

#[derive(Default)]
pub struct Server(Option<Session>);
struct Session {
    child: Child,
    _job: OwnedHandle,
    rpc: Rpc<BufReader<ChildStdout>, ChildStdin>,
    version: Option<String>,
}
impl Server {
    async fn start(&mut self, s: &Settings, dir: &Path) -> Result<()> {
        let cli = s
            .cli()
            .filter(|p| valid_cli(p))
            .ok_or(Failure::MissingCli)?;
        let home = s
            .home()
            .filter(|p| p.is_dir())
            .ok_or(Failure::MissingHome)?;
        let mut child = Command::new(cli)
            .args(["app-server", "--listen", "stdio://"])
            .env("CODEX_HOME", home)
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| Failure::Launch)?;
        let _job = job(&child)?;
        let mut rpc = Rpc {
            read: BufReader::new(child.stdout.take().ok_or(Failure::Launch)?),
            write: child.stdin.take().ok_or(Failure::Launch)?,
            next: 0,
        };
        let version = rpc.initialize().await?;
        self.0 = Some(Session {
            child,
            _job,
            rpc,
            version,
        });
        Ok(())
    }
    pub fn version(&self) -> Option<&str> {
        self.0.as_ref()?.version.as_deref()
    }
    async fn poll(&mut self, s: &Settings, dir: &Path) -> Result<Quota> {
        if self
            .0
            .as_mut()
            .is_some_and(|x| !matches!(x.child.try_wait(), Ok(None)))
        {
            self.0 = None;
        }
        if self.0.is_none() {
            self.start(s, dir).await?;
        }
        self.0.as_mut().ok_or(Failure::Launch)?.rpc.quota().await
    }
    pub async fn refresh(&mut self, s: &Settings, dir: &Path) -> Result<Quota> {
        let r = timeout(Duration::from_secs(30), self.poll(s, dir))
            .await
            .unwrap_or(Err(Failure::Timeout));
        if matches!(
            r,
            Err(Failure::Timeout | Failure::Protocol | Failure::Transport | Failure::Launch)
        ) {
            self.close().await;
        }
        r
    }
    pub async fn close(&mut self) {
        if let Some(mut session) = self.0.take() {
            drop(session.rpc);
            if timeout(Duration::from_secs(1), session.child.wait())
                .await
                .is_err()
            {
                let _ = session.child.start_kill();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn handshake_and_reject_server_requests() {
        let input = concat!(
            "{\"id\":1,\"result\":{\"userAgent\":\"codex_usage/1.2.3 (Windows)\"}}\n",
            "{\"method\":\"notice\"}\n",
            "{\"id\":100,\"method\":\"approval\"}\n",
            "{\"id\":2,\"result\":{\"account\":{\"type\":\"chatgpt\",\"email\":\"private\"}}}\n",
            "{\"id\":3,\"result\":{\"rateLimits\":{\"primary\":{\"usedPercent\":20}}}}\n"
        );
        let mut rpc = Rpc {
            read: input.as_bytes(),
            write: Vec::new(),
            next: 0,
        };
        assert_eq!(rpc.initialize().await.unwrap().as_deref(), Some("1.2.3"));
        assert_eq!(
            rpc.quota().await.unwrap().pools[0].windows[0].remaining,
            Some(80.)
        );
        let wire = String::from_utf8(rpc.write).unwrap();
        assert!(wire.contains("-32601") && wire.contains("initialized"));
        assert!(!wire.contains("private") && !wire.contains("experimentalApi"));
    }
    #[tokio::test]
    async fn unsupported_and_broken_replies() {
        for (line, err) in [
            (
                "{\"id\":1,\"result\":{\"account\":{\"type\":\"apiKey\"}}}\n",
                Failure::NonChat,
            ),
            (
                "{\"id\":1,\"result\":{\"account\":null}}\n",
                Failure::NotLoggedIn,
            ),
            (
                "{\"id\":1,\"error\":{\"code\":-32001}}\n",
                Failure::Throttled,
            ),
            ("garbage\n", Failure::Protocol),
            ("", Failure::Transport),
        ] {
            let mut rpc = Rpc {
                read: line.as_bytes(),
                write: Vec::new(),
                next: 0,
            };
            assert_eq!(rpc.quota().await.err(), Some(err));
            assert!(
                !err.allow_snapshot() || !matches!(err, Failure::NonChat | Failure::NotLoggedIn)
            );
        }
    }
}
