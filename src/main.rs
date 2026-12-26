#![windows_subsystem = "windows"]
mod analyze;
mod blocking;
mod checkup;
mod cloud;
mod config;
mod conns;
mod db;
mod desktop;
mod dnsbest;
mod dnspath;
mod engine;
mod games;
mod http;
mod ipv6;
mod mini;
#[path = "win.rs"]
mod os;
mod probes;
mod routes;
mod selfup;
mod serve;
mod services;
mod settings;
mod sources;
mod skycloud;
mod skywx;
mod speed;
mod stats;
mod tables;
mod traffic;
mod udp;
mod update;
mod util;
mod voice;
mod wall;
mod webpage;

use std::fs;
use std::path::{Path, PathBuf};

use util::{open_log, write_log};

pub struct App { pub home: PathBuf, pub cfg: config::Config }
/// 程式旁邊有 NetWatch 的 config.json 時，資料放在同一個資料夾；否則放在 %LOCALAPPDATA%\NetWatch
fn prepare() -> Result<App, String> {
    let here = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    let beside = fs::read_to_string(here.join("config.json")).ok().filter(|s| s.contains("\"regions\""));
    let home = match std::env::var_os("NETWATCH_HOME").filter(|h| !h.is_empty()) {
        Some(h) => PathBuf::from(h),
        None if beside.is_some() => here,
        None => PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("找不到 LOCALAPPDATA")?).join("NetWatch"),
    };
    fs::create_dir_all(home.join("data")).map_err(|e| format!("無法建立資料夾 {}：{e}", home.display()))?;
    let local = fs::read_to_string(home.join("config.local.json")).ok();
    let cfg = config::merge(beside.as_deref().unwrap_or(include_str!("../config.json")), local.as_deref())?;
    Ok(App { home, cfg })
}

fn main() {
    // 有系統管理員權限的小幫手，不碰設定檔與資料庫
    if let [_, k, port, token] = std::env::args().collect::<Vec<_>>().as_slice() && k == udp::ARG { return udp::helper(port.parse().unwrap_or(0), token); }
    let serve = std::env::args().any(|a| a == "--serve");
    std::panic::set_hook(Box::new(|i| write_log(&format!("程式錯誤：{i}"))));
    let r = prepare().and_then(|app| {
        let a: Vec<String> = std::env::args().collect();
        if let [_, k, pid, exe] = a.as_slice() && k == "--swap" {
            open_log(&app.home.join("data").join("netwatch.log"));
            selfup::swap(pid.parse().unwrap_or(0), Path::new(exe));
            return Ok(());
        }
        if !serve && !desktop::first_instance() { return Ok(()); }
        open_log(&app.home.join("data").join("netwatch.log"));
        let db = db::Db::open(&app.home.join("data").join("netwatch.db")).map_err(|e| format!("無法開啟監測資料庫：{e}"))?;
        if !serve { return desktop::run(app, db); }
        // 只提供網頁介面，供測試或搭配瀏覽器使用
        let e = engine::Engine::new(app.cfg, db, |_| {});
        e.start();
        let port = serve::serve(e, false)?;
        log!("NetWatch v{} 執行中：http://127.0.0.1:{port}", env!("CARGO_PKG_VERSION"));
        loop { std::thread::park(); }
    });
    if let Err(e) = r { write_log(&e); if !serve { desktop::message(&e); } std::process::exit(1); }
}
