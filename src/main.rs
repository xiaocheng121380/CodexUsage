#![windows_subsystem = "windows"]
mod app_server;
mod bridge;
mod core;
mod logs;
mod protocol;
mod quota;
mod report;
mod store;

use chrono::Utc;
use serde_json::json;
use std::{
    env, fs,
    path::Path,
    process::ExitCode,
    time::{Duration, Instant},
};
use tokio::{
    runtime::Builder,
    sync::{mpsc, oneshot},
};

async fn diagnose(dir: &Path) -> u8 {
    let (settings, corrupt) = store::Settings::load(dir);
    let mut index = logs::Index::default();
    let start = Instant::now();
    let first = index.scan(settings.home(), Utc::now());
    let cold = start.elapsed().as_millis();
    let start = Instant::now();
    let second = index.scan(settings.home(), Utc::now());
    let warm = start.elapsed().as_millis();
    let mut server = app_server::Server::default();
    let start = Instant::now();
    let result = server.refresh(&settings, &dir.join("workspace")).await;
    let info = json!({"version":env!("CARGO_PKG_VERSION"),"settingsError":corrupt,"cliVersion":server.version(),
        "live":result.is_ok(),"error":result.as_ref().err().map(|e|e.message()),
        "pools":result.as_ref().ok().map(|q|q.pools.len()),"rpcMs":start.elapsed().as_millis(),
        "coldMs":cold,"warmMs":warm,"records":first.rows.len(),"warmRecords":second.rows.len(),
        "skipped":second.bad,"partial":second.partial,"unreadable":second.unreadable,"snapshot":second.snapshot.is_some()});
    server.close().await;
    println!("{info}");
    if result.is_ok() { 0 } else { 1 }
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let smoke = matches!(args.as_slice(),[a] if a=="--smoke-test");
    let diagnostic = matches!(args.as_slice(),[a] if a=="--diagnose");
    if !(args.is_empty() || smoke || diagnostic) {
        return ExitCode::from(2);
    }
    let Some(dir) = store::data_dir() else {
        return ExitCode::from(2);
    };
    if fs::create_dir_all(dir.join("workspace")).is_err() {
        return ExitCode::from(2);
    }
    let Ok(runtime) = Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    else {
        return ExitCode::from(2);
    };
    if diagnostic {
        return ExitCode::from(runtime.block_on(diagnose(&dir)));
    }
    let (tx, rx) = mpsc::channel(128);
    let (quit, stop) = oneshot::channel();
    let worker = runtime.spawn(core::run(dir.clone(), smoke, rx, stop));
    let status = bridge::run(&dir, tx, smoke);
    let _ = quit.send(());
    runtime.block_on(async {
        let _ = tokio::time::timeout(Duration::from_secs(2), worker).await;
    });
    runtime.shutdown_timeout(Duration::from_millis(300));
    ExitCode::from(status as u8)
}
