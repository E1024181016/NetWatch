//! Android App 的入口：由 Java 載入，畫面的請求直接交給核心，不開網路連接埠
#![cfg(target_os = "android")]
mod analyze;
mod blocking;
mod checkup;
mod cloud;
mod config;
mod db;
mod dnsbest;
mod dnspath;
mod engine;
mod games;
mod http;
mod ipv6;
#[path = "droid.rs"]
mod os;
mod probes;
mod routes;
mod services;
mod settings;
mod sources;
mod skycloud;
mod skywx;
mod speed;
mod stats;
mod tables;
mod traffic;
mod update;
mod util;
mod webpage;

use engine::{Engine, Note};
use jni::objects::{GlobalRef, JByteArray, JClass, JLongArray, JString};
use jni::sys::{jboolean, jbyteArray, jstring};
use jni::{JNIEnv, JavaVM};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, OnceLock};

static ENGINE: OnceLock<Arc<Engine>> = OnceLock::new();
static JAVA: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();
static NOTES: Mutex<Option<Receiver<Note>>> = Mutex::new(None);

fn text(env: &mut JNIEnv, s: &JString) -> String { env.get_string(s).map(Into::into).unwrap_or_default() }
fn out(env: &mut JNIEnv, s: &str) -> jstring { env.new_string(s).map_or(std::ptr::null_mut(), |s| s.into_raw()) }
/// 手機開機以來的總流量
fn counters() -> Option<(u64, u64)> {
    let (vm, class) = JAVA.get()?;
    let mut env = vm.attach_current_thread().ok()?;
    let r = env.call_static_method(<&JClass>::from(class.as_obj()), "counters", "()[J", &[]).and_then(|v| v.l());
    let Ok(o) = r else { let _ = env.exception_clear(); return None };
    let mut b = [0i64; 2];
    env.get_long_array_region(JLongArray::from(o), 0, &mut b).ok()?;
    (b[0] >= 0 && b[1] >= 0).then_some((b[0] as u64, b[1] as u64))
}
/// 以系統的文字轉語音唸出；空字串代表停止
fn speak(text: &str, volume: u32, rate: i32) -> String {
    let go = || -> jni::errors::Result<String> {
        let Some((vm, class)) = JAVA.get() else { return Ok("語音尚未準備好".into()) };
        let mut env = vm.attach_current_thread()?;
        let t = env.new_string(text)?;
        let r = env.call_static_method(<&JClass>::from(class.as_obj()), "speak", "(Ljava/lang/String;II)Ljava/lang/String;", &[(&t).into(), (volume as i32).into(), rate.into()]).and_then(|v| v.l());
        match r { Ok(o) => Ok(env.get_string(&JString::from(o))?.into()), Err(e) => { let _ = env.exception_clear(); Err(e) } }
    };
    go().unwrap_or_else(|_| "無法使用語音".into())
}
fn init(home: &str) -> Result<(), String> {
    let home = std::path::Path::new(home);
    std::fs::create_dir_all(home).map_err(|e| e.to_string())?;
    util::open_log(&home.join("netwatch.log"));
    std::panic::set_hook(Box::new(|i| util::write_log(&format!("程式錯誤：{i}"))));
    let mut cfg = config::merge(include_str!("../config.json"), None)?;
    // 手機要省電與行動數據，較耗流量的檢查放慢
    cfg.service_interval_sec = cfg.service_interval_sec.max(120);
    cfg.blocking.interval_sec = cfg.blocking.interval_sec.max(600);
    let db = db::Db::open(&home.join("netwatch.db")).map_err(|e| format!("無法開啟監測資料庫：{e}"))?;
    db.set_net(&os::net().map_or("none:".into(), |n| n.id));
    let (tx, rx) = channel();
    *util::lock(&NOTES) = Some(rx);
    let tx = Mutex::new(tx);
    let e = Engine::new(cfg, db, move |n| { let _ = util::lock(&tx).send(n); });
    e.start();
    let _ = ENGINE.set(e);
    log!("NetWatch v{} 執行中", env!("CARGO_PKG_VERSION"));
    Ok(())
}

/// 成功回傳空字串，否則為錯誤說明
#[unsafe(no_mangle)]
extern "system" fn Java_app_netwatch_monitor_Core_start(mut env: JNIEnv, class: JClass, home: JString) -> jstring {
    if let (Ok(vm), Ok(c)) = (env.get_java_vm(), env.new_global_ref(&class)) { let _ = JAVA.set((vm, c)); let _ = os::COUNTERS.set(counters); let _ = os::SPEAK.set(speak); }
    let home = text(&mut env, &home);
    let r = if ENGINE.get().is_some() { Ok(()) } else { catch_unwind(|| init(&home)).unwrap_or_else(|_| Err("核心啟動失敗".into())) };
    out(&mut env, &r.err().unwrap_or_default())
}
/// id 為空代表沒有網路
#[unsafe(no_mangle)]
extern "system" fn Java_app_netwatch_monitor_Core_network(mut env: JNIEnv, _c: JClass, id: JString, name: JString, gateway: JString, dns: JString, metered: jboolean) {
    let [id, name, gateway, dns] = [&id, &name, &gateway, &dns].map(|s| text(&mut env, s));
    let old = os::net().map(|n| n.id);
    let net = (!id.is_empty()).then(|| os::Net { id: id.clone(), name, gateway: gateway.parse().ok(), dns: dns.split_whitespace().map(Into::into).collect(), metered: metered != 0 });
    os::set_net(net);
    if let Some(e) = ENGINE.get() { let _ = catch_unwind(AssertUnwindSafe(|| e.network_changed(old.as_deref() != Some(&id)))); }
}
#[unsafe(no_mangle)]
extern "system" fn Java_app_netwatch_monitor_Core_active(_e: JNIEnv, _c: JClass, on: jboolean) { os::set_active(on != 0); if on == 0 && let Some(e) = ENGINE.get() { e.save(); } }
#[unsafe(no_mangle)]
extern "system" fn Java_app_netwatch_monitor_Core_background(_e: JNIEnv, _c: JClass, on: jboolean) { os::BACKGROUND.store(on != 0, Ordering::Relaxed); }
/// 背景檢查一次，需時約 20 秒
#[unsafe(no_mangle)]
extern "system" fn Java_app_netwatch_monitor_Core_check(_e: JNIEnv, _c: JClass, metered: jboolean) { if let Some(e) = ENGINE.get() { let _ = catch_unwind(AssertUnwindSafe(|| e.check_once(metered != 0))); } }
/// 第一行為「狀態碼 類型 快取」，其後為內容
#[unsafe(no_mangle)]
extern "system" fn Java_app_netwatch_monitor_Core_request(mut env: JNIEnv, _c: JClass, method: JString, url: JString) -> jbyteArray {
    let (method, url) = (text(&mut env, &method), text(&mut env, &url));
    let r = match ENGINE.get() { Some(e) => catch_unwind(AssertUnwindSafe(|| http::handle(e, method == "POST", &url))).unwrap_or_else(|_| http::err(500, "internal")), None => http::err(503, "核心尚未啟動") };
    let mut b = format!("{}\n{}\n{}\n", r.code, r.mime, r.cache).into_bytes();
    b.extend_from_slice(&r.body);
    env.byte_array_from_slice(&b).map_or(std::ptr::null_mut(), JByteArray::into_raw)
}
/// 等候下一則狀態或事件；沒有時回傳空字串
#[unsafe(no_mangle)]
extern "system" fn Java_app_netwatch_monitor_Core_next(mut env: JNIEnv, _c: JClass) -> jstring {
    let n = { let g = util::lock(&NOTES); match g.as_ref().map(|r| r.recv_timeout(util::secs(30))) { Some(Ok(n)) => Some(n), Some(Err(RecvTimeoutError::Timeout)) => None, _ => { std::thread::sleep(util::secs(1)); None } } };
    let s = match n { Some(Note::Event { level, title, detail }) => format!("E\n{level}\n{title}\n{detail}"), Some(Note::Update { title, detail }) => format!("E\ngood\n{title}\n{detail}"), Some(Note::Status { level, title }) => format!("S\n{level}\n{title}"), None => String::new() };
    out(&mut env, &s)
}
