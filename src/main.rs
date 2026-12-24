#![windows_subsystem = "windows"]
mod analyze;
mod blocking;
mod config;
mod db;
mod desktop;
mod dnspath;
mod engine;
mod http;
mod probes;
mod routes;
mod services;
mod sources;
mod tables;
mod traffic;
mod util;
mod win;

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static LOG: Mutex<Option<File>> = Mutex::new(None);
#[macro_export]
macro_rules! log { ($($a:tt)*) => { $crate::write_log(&format!($($a)*)) }; }
pub fn write_log(s: &str) {
    let l = format!("{} {s}", chrono::Local::now().format("%Y/%m/%d %H:%M:%S"));
    eprintln!("{l}");
    if let Some(f) = util::lock(&LOG).as_mut() { let _ = writeln!(f, "{l}"); }
}
/// 接續寫入，重新啟動後仍查得到先前的錯誤；超過 1 MB 時換新檔並保留前一份
fn open_log(p: &Path) {
    if fs::metadata(p).is_ok_and(|m| m.len() > 1 << 20) { let _ = fs::rename(p, p.with_extension("old.log")); }
    *util::lock(&LOG) = OpenOptions::new().create(true).append(true).open(p).ok();
}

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
    let serve = std::env::args().any(|a| a == "--serve");
    std::panic::set_hook(Box::new(|i| write_log(&format!("程式錯誤：{i}"))));
    let r = prepare().and_then(|app| {
        if !serve && !desktop::first_instance() { return Ok(()); }
        open_log(&app.home.join("data").join("netwatch.log"));
        let db = db::Db::open(&app.home.join("data").join("netwatch.db")).map_err(|e| format!("無法開啟監測資料庫：{e}"))?;
        if !serve { return desktop::run(app, db); }
        // 只提供網頁介面，供測試或搭配瀏覽器使用
        let e = engine::Engine::new(app.cfg, db, |_| {});
        e.start();
        let port = http::serve(e, false)?;
        log!("NetWatch v{} 執行中：http://127.0.0.1:{port}", env!("CARGO_PKG_VERSION"));
        loop { std::thread::park(); }
    });
    if let Err(e) = r { write_log(&e); if !serve { desktop::message(&e); } std::process::exit(1); }
}
