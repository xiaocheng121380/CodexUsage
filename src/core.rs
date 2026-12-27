use crate::{
    app_server::{Failure, Server},
    bridge::{Action, Input, action, emit, event},
    logs::{Index, Row, Tokens, Usage},
    protocol::{Command, request, response},
    quota::{Alerts, Quota},
    report::Filter,
    store::{Settings, valid_cli},
};
use chrono::{TimeDelta, Utc};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::{
    sync::{Mutex, mpsc, oneshot},
    task::JoinSet,
    time::{Instant, sleep_until},
};

type Reply = Result<Value, &'static str>;
enum Update {
    Local(Usage),
    Account(Result<Quota, Failure>, Option<String>),
}
struct Dialog {
    id: u64,
    action: Action,
}
struct Core {
    dir: PathBuf,
    smoke: bool,
    settings: Settings,
    corrupt: bool,
    tray: bool,
    server: Arc<Mutex<Server>>,
    index: Arc<std::sync::Mutex<Index>>,
    tasks: JoinSet<Update>,
    next: Instant,
    usage: Usage,
    live: Option<Result<Quota, Failure>>,
    version: Option<String>,
    alerts: Alerts,
    dialog: Option<Dialog>,
}

fn later() -> Instant {
    Instant::now() + Duration::from_secs(60)
}
impl Core {
    fn bootstrap(&self) -> Value {
        json!({"version":env!("CARGO_PKG_VERSION"),"settings":self.settings,"home":self.settings.home(),
            "cli":self.settings.cli(),"cliVersion":self.version,"tray":self.tray,"corrupt":self.corrupt})
    }
    fn overview(&self) -> Value {
        let (q, error, source) = match &self.live {
            Some(Ok(q)) => (Some(q), None, "live"),
            Some(Err(e)) if e.allow_snapshot() && self.usage.snapshot.is_some() => {
                (self.usage.snapshot.as_ref(), Some(e.message()), "snapshot")
            }
            Some(Err(e)) => (None, Some(e.message()), "unknown"),
            None => (None, None, "loading"),
        };
        let details: Vec<Vec<_>> = q
            .iter()
            .flat_map(|q| q.pools.iter())
            .map(|p| p.windows.iter().map(|w| self.usage.window(w)).collect())
            .collect();
        json!({"quota":q,"details":details,"source":source,"error":error,
            "low":source=="live" && q.is_some_and(Quota::low),"busy":!self.tasks.is_empty(),
            "usage":self.usage.report(&Filter{days:30,model:None})})
    }
    fn refresh(&mut self) {
        if !self.tasks.is_empty() {
            return;
        }
        self.next = later();
        if self.smoke {
            self.tasks.spawn(async {
                let q = Quota::live(
                    &json!({"rateLimits":{"primary":{"usedPercent":33,"windowDurationMins":10080,
                    "resetsAt":(Utc::now()+TimeDelta::days(3)).timestamp()}}}),
                    Some("test"),
                )
                .ok_or(Failure::Protocol);
                Update::Account(q, None)
            });
            self.tasks.spawn(async {
                let now = Utc::now();
                Update::Local(Usage {
                    scanned: Some(now),
                    rows: vec![Row {
                        at: now,
                        model: "test".into(),
                        tokens: Tokens {
                            input: 30,
                            cached: 12,
                            output: 8,
                            total: 38,
                        },
                    }],
                    ..Default::default()
                })
            });
        } else {
            let index = self.index.clone();
            let home = self.settings.home();
            self.tasks.spawn_blocking(move || {
                Update::Local(
                    index
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .scan(home, Utc::now()),
                )
            });
            let server = self.server.clone();
            let settings = self.settings.clone();
            let dir = self.dir.join("workspace");
            self.tasks.spawn(async move {
                let mut server = server.lock().await;
                let q = server.refresh(&settings, &dir).await;
                Update::Account(q, server.version().map(String::from))
            });
        }
        event("changed", json!({"busy":true}));
    }

    fn update(&mut self, result: Result<Update, tokio::task::JoinError>) {
        match result {
            Ok(Update::Local(u)) => self.usage = u,
            Ok(Update::Account(q, version)) => {
                if let Ok(current) = &q {
                    if self.alerts.update(current) {
                        action(Action::Notify, 0)
                    }
                } else if matches!(q, Err(Failure::NotLoggedIn | Failure::NonChat)) {
                    self.alerts = Alerts::default();
                }
                self.live = Some(q);
                self.version = version;
            }
            Err(_) => {
                self.live = Some(Err(Failure::Transport));
                event("error", json!("数据读取失败，请重试。"));
            }
        }
        if self.tasks.is_empty() {
            self.next = later();
        }
        event("changed", json!({"busy":!self.tasks.is_empty()}));
    }
    fn settings(&mut self, s: Settings) -> Reply {
        let paths = s.cli != self.settings.cli || s.home != self.settings.home;
        if paths && !self.tasks.is_empty() {
            return Err("请等待本次刷新结束后再更换路径。");
        }
        if !self.smoke {
            s.save(&self.dir)
                .map_err(|_| "保存设置失败，请检查应用数据目录权限。")?;
        }
        self.settings = s;
        self.corrupt = false;
        self.next = later();
        if paths {
            self.live = None;
            self.usage = Usage::default();
            self.alerts = Alerts::default();
            self.version = None;
            self.server = Arc::default();
            self.index = Arc::default();
            self.refresh();
        }
        Ok(self.bootstrap())
    }
    fn complete(&mut self, id: u64, status: i32, path: Option<PathBuf>) -> Reply {
        let Some(dialog) = self.dialog.take_if(|d| d.id == id) else {
            return Err("窗口请求已过期。");
        };
        if status == 0 {
            return Ok(Value::Null);
        }
        if status != 1 {
            return Err("系统无法完成窗口操作。");
        }
        match dialog.action {
            Action::Folder | Action::Executable => {
                let p = path.ok_or("没有选择路径。")?;
                let mut s = self.settings.clone();
                if dialog.action == Action::Folder {
                    if !p.is_absolute() || !p.is_dir() {
                        return Err("请选择有效的 Codex 数据目录。");
                    }
                    s.home = Some(p);
                } else {
                    if !valid_cli(&p) {
                        return Err("请选择可信的 codex.exe 文件。");
                    }
                    s.cli = Some(p);
                }
                self.settings(s)
            }
            _ => Err("未知文件选择请求。"),
        }
    }
    fn execute(&mut self, id: u64, c: Command) -> Result<Option<Value>, &'static str> {
        let a = match c {
            Command::Hello => {
                return Ok(Some(
                    json!({"version":env!("CARGO_PKG_VERSION"),"smoke":self.smoke}),
                ));
            }
            Command::Bootstrap => return Ok(Some(self.bootstrap())),
            Command::Refresh => {
                self.refresh();
                return Ok(Some(json!(true)));
            }
            Command::Overview => return Ok(Some(self.overview())),
            Command::Usage(f) => return Ok(Some(self.usage.report(&f))),
            Command::Update(p) => {
                let s = Settings {
                    theme: p.theme,
                    auto_refresh: p.auto_refresh,
                    ..self.settings.clone()
                };
                return self.settings(s).map(Some);
            }
            Command::ResetPaths => {
                return self
                    .settings(Settings {
                        home: None,
                        cli: None,
                        ..self.settings.clone()
                    })
                    .map(Some);
            }
            Command::ChooseHome => Action::Folder,
            Command::ChooseCli => Action::Executable,
            Command::Test(ok) if self.smoke => {
                action(
                    if ok {
                        Action::TestPass
                    } else {
                        Action::TestFail
                    },
                    id,
                );
                return Ok(None);
            }
            Command::Test(_) => return Err("未启用测试模式。"),
        };
        if self.dialog.is_some() {
            return Err("请先完成当前窗口操作。");
        }
        self.dialog = Some(Dialog { id, action: a });
        action(a, id);
        Ok(None)
    }
    fn handle(&mut self, input: Input) {
        match input {
            Input::Tray(tray) => {
                self.tray = tray;
                event("tray", json!(tray))
            }
            Input::Dialog { id, status, path } => {
                emit(response(id, self.complete(id, status, path)))
            }
            Input::Message(line) => {
                let (id, c) = request(&line);
                let r = c.and_then(|c| self.execute(id, c));
                if let Some(result) = r.transpose() {
                    emit(response(id, result))
                }
            }
        }
    }
}

pub async fn run(
    dir: PathBuf,
    smoke: bool,
    mut input: mpsc::Receiver<Input>,
    mut quit: oneshot::Receiver<()>,
) {
    let (settings, corrupt) = if smoke {
        (Settings::default(), false)
    } else {
        Settings::load(&dir)
    };
    let mut core = Core {
        settings,
        corrupt,
        dir,
        smoke,
        tray: false,
        server: Arc::default(),
        index: Arc::default(),
        tasks: JoinSet::new(),
        next: later(),
        usage: Usage::default(),
        live: None,
        version: None,
        alerts: Alerts::default(),
        dialog: None,
    };
    loop {
        tokio::select! {
            _=&mut quit=>break,
            Some(msg)=input.recv()=>core.handle(msg),
            Some(update)=core.tasks.join_next()=>core.update(update),
            _=sleep_until(core.next), if core.settings.auto_refresh && core.tasks.is_empty() && !smoke=>core.refresh(),
        }
    }
    core.tasks.abort_all();
    core.server.lock().await.close().await;
}
