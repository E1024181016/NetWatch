//! 監測排程與目前狀態
use crate::analyze::{self as an, Baseline};
use crate::blocking::{self, Block};
use crate::cloud;
use crate::config::{Config, Resolver, Target};
use crate::db::Db;
use crate::dnspath::{self, SiteState};
use crate::probes::{self, Probe};
use crate::routes::{self, Hop, HopInfo, RouteState, Segment};
use crate::services::{self, Alert, Notice, Seen};
use crate::settings::Settings;
use crate::tables::{self as T, get};
use crate::traffic::{self, Usage};
use crate::util::{lock, now, par, secs, DAY};
use crate::{log, os, skycloud, skywx, sources, update};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

mod lab;
mod replay;
mod reroute;
#[cfg(not(target_os = "android"))]
mod gamewatch;
#[cfg(not(target_os = "android"))]
mod programs;

pub enum Note { Event { level: String, title: String, detail: String }, Status { level: String, title: String },
    /// 有新版本；只通知一次
    Update { title: String, detail: String } }

#[derive(Clone, Serialize, Deserialize)]
struct RouteRec { at: i64, ip: String, reached: bool, max: u8, hops: Vec<Hop>, segments: Vec<Segment>, state: RouteState, #[serde(default)] stable: Vec<Segment> }
#[derive(Clone, Serialize, Deserialize)]
struct DnsRec { at: i64, max: u8, reached: bool, segments: Vec<Segment>, site: SiteState }
#[derive(Clone, Default)]
struct Src { data: Option<Arc<Value>>, ts: Option<i64>, error: Option<String> }
#[derive(Default, Serialize, Deserialize)]
struct Last { level: Option<String>, title: Option<String> }
#[derive(Default)]
struct Mem {
    ips: BTreeMap<String, String>, resolved: HashMap<String, i64>, auth: HashMap<String, String>,
    base: HashMap<String, Baseline>, dns_base: HashMap<String, Baseline>,
    gateway: (Option<String>, Option<bool>), src: HashMap<&'static str, Src>, state: Value, last: Last, pending: Option<String>, good_since: Option<i64>,
    routes: BTreeMap<String, RouteRec>, hops: BTreeMap<String, HopInfo>, dns_paths: BTreeMap<String, DnsRec>,
    official: BTreeMap<String, Notice>, svc_alerts: BTreeMap<String, String>, svc_view: Vec<Value>, local_fault: bool,
    blocks: BTreeMap<String, Block>, block_view: Value, usage: Option<Usage>, rates: VecDeque<[f64; 2]>,
}
struct Path { ip: String, reached: bool, max: u8, hops: Vec<Hop>, segments: Vec<Segment>, sig: Vec<String> }

#[cfg(not(target_os = "android"))]
fn on_desk() -> bool { crate::wall::on() }
#[cfg(target_os = "android")]
fn on_desk() -> bool { false }
/// 視窗程式提供的功能：小視窗、全螢幕、桌布、更新與更新進度
pub struct Desk { pub mini: fn(bool), pub full: fn(bool), pub wall: fn(bool), pub update: fn(), pub progress: fn() -> Value }
/// 小視窗需要的摘要；regions 為 (代號, 名稱, 是否境內, 狀態, 最快端點的延遲)
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg(not(target_os = "android"))]
pub struct Glance { pub level: String, pub title: String, pub regions: Vec<(String, String, bool, &'static str, Option<f64>)> }
pub struct Engine {
    /// 由電腦版的視窗程式處理的動作；其他平台不設定
    desk: std::sync::OnceLock<Desk>, mini_on: std::sync::atomic::AtomicBool,
    pub cfg: Config, set: Mutex<Arc<Settings>>, pub db: Db, targets: Vec<Target>, resolvers: Mutex<Arc<Vec<Resolver>>>, checkers: Vec<Resolver>,
    m: Mutex<Mem>, notify: Box<dyn Fn(Note) + Send + Sync>,
    svc_want: Mutex<String>, svc_run: Mutex<()>, svc_cache: Mutex<HashMap<String, Value>>,
    lab: lab::Lab,
    #[cfg(not(target_os = "android"))]
    peers: programs::Peers,
    /// 目前採用的雲端位址清單與整理好的結果
    nets: Mutex<(Option<Arc<Value>>, cloud::Nets)>,
    #[cfg(not(target_os = "android"))]
    game: gamewatch::GameWatch,
}

fn logo(id: Option<&str>) -> Option<&str> { id.filter(|i| crate::http::has_icon(i)) }
/// 去掉 IPv6 位址後的介面編號；編號只供查詢使用，重開機後可能改變
fn bare(ip: &str) -> &str { ip.split('%').next().unwrap_or(ip) }
fn rank(l: &str) -> u8 { match l { "warning" => 1, "serious" => 2, "critical" => 3, _ => 0 } }
fn seg_view(s: &[Segment]) -> Vec<Value> { s.iter().map(|s| json!({ "org": s.org, "places": s.places, "icon": logo(get(T::ORG_ICON, &s.org)) })).collect() }
pub(crate) fn arr(v: &Value) -> &[Value] { v.as_array().map_or(&[], |a| a) }
pub(crate) fn st<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }
#[cfg(target_os = "android")]
fn mobile() -> Value { json!({ "net": os::net().map(|n| n.name), "metered": os::metered(), "background": os::BACKGROUND.load(std::sync::atomic::Ordering::Relaxed) }) }
#[cfg(not(target_os = "android"))]
fn mobile() -> Value { Value::Null }
fn capacity(id: &str) -> Value { json!(get(T::CAPACITY, id).map(|(t, more, old, src)| json!({ "tbps": t, "more": more, "old": old, "src": src }))) }
const SOURCES: [&str; 14] = ["hosting", "space", "aurora", "storms", "sats", "outages", "clouds", "update", "cables", "faults", "maintenance", "ioda", "blocklist", "tpix"];
/// 地圖已移除的舊海纜
const APCN2: [&str; 5] = ["jp", "kr", "cn", "hk", "sg"];

impl Engine {
    fn list_resolvers(cfg: &Config) -> Vec<Resolver> {
        let system = os::system_resolvers();
        let mut list: Vec<Resolver> = system.iter().filter(|ip| !cfg.dns.resolvers.iter().any(|r| r.ip.as_ref() == Some(ip)))
            .map(|ip| Resolver { id: format!("sys-{}", bare(ip)), name: "本機設定的 DNS".into(), ip: Some(ip.clone()), group: "system".into(), system: true, ..Default::default() }).collect();
        list.extend(cfg.dns.resolvers.iter().map(|r| Resolver { system: r.ip.as_ref().is_some_and(|i| system.contains(i)), ..r.clone() }));
        list.extend(cfg.dns.authoritative.iter().map(|r| Resolver { group: "auth".into(), ..r.clone() }));
        list
    }
    fn resolvers(&self) -> Arc<Vec<Resolver>> { lock(&self.resolvers).clone() }
    pub fn new(cfg: Config, db: Db, notify: impl Fn(Note) + Send + Sync + 'static) -> Arc<Engine> {
        let resolvers = Mutex::new(Arc::new(Self::list_resolvers(&cfg)));
        let mut m = Mem {
            ips: db.get("ips").map(|x| x.0).unwrap_or_default(), routes: db.get(&db.key("routes")).map(|x| x.0).unwrap_or_default(), hops: db.get("hops").map(|x| x.0).unwrap_or_default(),
            dns_paths: db.get(&db.key("dnsPaths")).map(|x| x.0).unwrap_or_default(), official: db.get("official").map(|x| x.0).unwrap_or_default(), svc_alerts: db.get("svcAlerts").map(|x| x.0).unwrap_or_default(),
            blocks: db.get("blocks").map(|x| x.0).unwrap_or_default(), usage: db.get("usage").map(|x| x.0), last: db.get("last").map(|x| x.0).unwrap_or_default(),
            block_view: json!({ "at": null, "platforms": [] }), state: json!({}), ..Default::default()
        };
        for k in SOURCES { if let Some((v, ts)) = db.get::<Value>(&format!("src:{k}")) { m.src.insert(k, Src { data: Some(Arc::new(v)), ts: Some(ts), error: None }); } }
        let checkers = cfg.dns.resolvers.iter().chain(&cfg.blocking.extra_resolvers).cloned().collect();
        let targets = cfg.regions.iter().flat_map(|r| r.targets.clone()).collect();
        let lab = lab::Lab::load(&db);
        let set = Mutex::new(Arc::new(db.get("settings").map(|x| x.0).unwrap_or_default()));
        Arc::new(Engine { desk: Default::default(), mini_on: Default::default(), cfg, set, lab, #[cfg(not(target_os = "android"))] peers: Default::default(), #[cfg(not(target_os = "android"))] game: Default::default(), nets: Default::default(), db, targets, resolvers, checkers, m: Mutex::new(m), notify: Box::new(notify), svc_want: Default::default(), svc_run: Default::default(), svc_cache: Default::default() })
    }

    pub fn start(self: &Arc<Self>) {
        self.baselines();
        self.evaluate();
        self.view_services(false);
        let c = &self.cfg;
        self.repeat("基準值", 120, 120, |e| e.baselines());
        self.repeat("清理", 60, 6 * 3600, |e| e.db.prune(e.cfg.retention_days));
        self.repeat_by("延遲", 0, |e| e.set().probe(&e.cfg), |e| e.probe_round());
        self.repeat("DNS", 0, c.dns_interval_sec, |e| e.dns_round());
        self.repeat("IPv6", 8, 60, |e| e.v6_round());
        self.repeat("流量", 0, 10, |e| e.usage_round());
        if !c.services.is_empty() {
            self.repeat_by("服務", 2, |e| e.set().service(&e.cfg), |e| e.service_round());
            self.repeat("官方狀態", 3, 300, |e| { let o = services::fetch_official(&e.services()); e.db.set("official", &o); lock(&e.m).official = o; e.view_services(false); });
        }
        if !c.blocking.platforms.is_empty() { self.repeat("封鎖檢查", 1, c.blocking.interval_sec, |e| e.block_round()); }
        // 清單約 12 MB，每天只抓一次；失敗時每小時重試
        self.repeat("封鎖清單", 15, 3600, |e| if !os::metered() && e.stale("blocklist", DAY) { e.refresh("blocklist", || { let r = blocking::fetch_list()?; e.db.set_blocklist(&r).map_err(|x| x.to_string())?; Ok(blocking::list_stats(&r, &e.cfg.blocking.platforms)) }); });
        // 用來分辨雲端的 Anycast 入口與固定機房；約 3 MB，每週更新一次
        self.repeat("雲端位址", 5, 3600, |e| if !os::metered() && e.stale("clouds", 7 * DAY) { e.refresh("clouds", cloud::fetch); });
        self.repeat("路由", 6, 180, |e| e.route_round()); // 等端點位址解析完成
        self.repeat("DNS 路徑", 6, 180, |e| e.dns_path_round());
        self.repeat("IODA", 4, 600, |e| { e.refresh("ioda", sources::fetch_ioda); });
        self.repeat("全球斷網", 9, 900, |e| if !os::metered() || e.stale("outages", DAY / 4) {
            let old = lock(&e.m).src.get("outages").and_then(|s| Some((s.data.clone()?, s.ts?)));
            e.refresh("outages", || sources::fetch_outages(old.as_ref().map(|o| (&*o.0, o.1))));
        });
        self.repeat("太空天氣", 11, 900, |e| if !os::metered() || e.stale("space", DAY / 8) { e.refresh("space", skywx::fetch_space); });
        self.repeat("雲端機房", 15, 900, |e| if !os::metered() || e.stale("hosting", DAY / 12) {
            let old = Self::data(&lock(&e.m), "hosting");
            // 各服務目前連到的位址屬於哪個機房；查不到的不推測
            e.refresh("hosting", || skycloud::fetch(old.as_deref()).map(|mut v| {
                v["via"] = par(&e.services(), |s| {
                    let ip = probes::resolve_host(&s.host)?;
                    let at = if skycloud::is_cf(&ip) { "cf".into() } else { e.region(&ip)? };
                    Some((s.id.clone(), json!(at)))
                }).into_iter().flatten().collect::<serde_json::Map<_, _>>().into();
                v
            }));
        });
        self.repeat("颱風", 13, 3600, |e| if !os::metered() || e.stale("storms", DAY / 4) {
            let old = Self::data(&lock(&e.m), "storms");
            e.refresh("storms", || skywx::fetch_storms(old.as_deref()));
        });
        self.repeat("維修公告", 4, 1800, |e| { e.refresh("maintenance", sources::fetch_maintenance); });
        self.repeat("TPIX", 4, 300, |e| { e.refresh("tpix", traffic::fetch_tpix); });
        self.repeat("新版本", 20, 3600, |e| if e.set().update(&e.cfg) { if e.stale("update", DAY / 2) { e.check_update(); } else { e.tell_update(); } });
        // 障礙定位需要海纜路線，因此先取得地圖
        self.repeat("海纜", 4, 1800, |e| { if e.stale("cables", 7 * DAY) || Self::data(&lock(&e.m), "cables").is_none_or(|d| d["v"] != sources::CABLES_V) { e.refresh("cables", sources::fetch_cables); } e.refresh_faults(); });
    }
    /// 比目前新的版本
    pub fn new_version(&self) -> Option<String> {
        let v = Self::data(&lock(&self.m), "update")?["version"].as_str()?.to_string();
        update::newer(&v, env!("CARGO_PKG_VERSION")).then_some(v)
    }
    /// 每個新版本只通知一次；回傳錯誤訊息
    pub fn check_update(&self) -> Option<String> {
        self.refresh("update", update::fetch);
        if let Some(e) = lock(&self.m).src.get("update").and_then(|s| s.error.clone()) { return Some(e); }
        self.tell_update();
        None
    }
    /// 勿擾時段內先不通知，之後再補
    fn tell_update(&self) {
        if !self.allows("update", "good") { return; }
        if let Some(v) = self.new_version() && self.db.get::<String>("toldUpdate").is_none_or(|x| x.0 != v) {
            self.db.set("toldUpdate", &v);
            log!("有新版本 {v}");
            self.speak(&format!("NetWatch 有新版本 {v}"), "");
            (self.notify)(Note::Update { title: format!("NetWatch 有新版本 {v}"), detail: format!("目前是 {}。{}", env!("CARGO_PKG_VERSION"), if self.desk.get().is_some() { "點這則通知開啟 NetWatch，再按右上方的更新。" } else { "可到 GitHub 下載新版。" }) });
        }
    }
    /// 單次出錯只記錄，下一輪照常
    fn repeat(self: &Arc<Self>, name: &'static str, delay: u64, every: u64, f: impl Fn(&Engine) + Send + 'static) { self.repeat_by(name, delay, move |_| every, f); }
    fn repeat_by(self: &Arc<Self>, name: &'static str, delay: u64, every: impl Fn(&Engine) -> u64 + Send + 'static, f: impl Fn(&Engine) + Send + 'static) {
        let e = self.clone();
        std::thread::spawn(move || {
            os::pause(secs(delay));
            loop {
                os::wait_active();
                if !os::online() { os::pause(secs(3)); continue; }
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&e))).is_err() { log!("排程「{name}」發生錯誤，下一輪重試"); }
                os::pause(secs(every(&e)));
            }
        });
    }
    /// 保存尚未寫入的用量
    pub fn save(&self) {
        if let Some(u) = &lock(&self.m).usage { self.db.set("usage", u); }
        self.db.checkpoint();
    }
    /// 手機換到另一個網路：量測紀錄、路由與基準值都換成該網路自己的
    #[cfg(target_os = "android")]
    pub fn network_changed(&self, other: bool) {
        *lock(&self.resolvers) = Arc::new(Self::list_resolvers(&self.cfg));
        if other && let Some(n) = os::net() {
            self.db.set_net(&n.id);
            { let mut m = lock(&self.m);
              m.routes = self.db.get(&self.db.key("routes")).map(|x| x.0).unwrap_or_default();
              m.dns_paths = self.db.get(&self.db.key("dnsPaths")).map(|x| x.0).unwrap_or_default();
              m.resolved.clear(); m.pending = None; m.gateway = Default::default(); }
            lock(&self.svc_cache).clear();
            self.baselines();
        }
        self.evaluate();
        self.view_services(false);
    }
    /// 背景檢查：短時間內量 3 回合，足以確認中斷；行動數據時略過較耗流量的項目
    #[cfg(target_os = "android")]
    pub fn check_once(&self, metered: bool) {
        if os::active() || !os::online() { return; }
        if let Some(ip) = self.targets.first().and_then(|t| self.target_ip(t)) { let _ = probes::probe_target(&ip, 443); } // 先喚醒無線電，避免第一次量測偏慢
        for i in 0..3 {
            if i > 0 { std::thread::sleep(secs(3)); }
            if os::active() || !os::online() { return; }
            self.probe_round();
            if i < 2 { self.dns_round(); }
        }
        if self.stale("faults", if metered { 6 } else { 2 } * 3_600_000) { self.refresh_faults(); }
        if metered { return; }
        self.service_round();
        self.block_round();
        self.baselines();
    }

    // ---------- 設定 ----------
    fn set(&self) -> Arc<Settings> { lock(&self.set).clone() }
    fn services(&self) -> Vec<crate::config::Service> { let s = self.set(); self.cfg.services.iter().filter(|x| !s.svc_off.contains(&x.id)).cloned().collect() }
    /// 回顧歷史紀錄時採用的量測間隔（毫秒）
    fn past_probe(&self) -> i64 { let s = self.set(); s.probe(&self.cfg).max(s.slow[0]) as i64 * 1000 }
    fn past_service(&self) -> i64 { let s = self.set(); s.service(&self.cfg).max(s.slow[1]) as i64 * 1000 }
    pub fn settings(&self) -> Value { let mut v = self.set().view(&self.cfg); v["mobile"] = json!(os::MOBILE); v["voices"] = json!(os::voices().into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>()); v }
    fn speak(&self, title: &str, detail: &str) { let s = self.set(); if s.voice.on { os::say(&crate::settings::spoken(title, detail, s.voice.full), &s.voice); } }
    /// 以目前的設定試聽，不受勿擾時段限制
    pub fn try_voice(&self) -> Result<(), String> { os::try_say("NetWatch 語音播報測試。海外連線正常，目前沒有新的海纜障礙。", &self.set().voice) }
    pub fn change(&self, key: &str, value: &str) -> Result<Value, &'static str> {
        { let mut g = lock(&self.set); let mut s = (**g).clone(); s.set(&self.cfg, key, value)?; self.db.set("settings", &s); *g = Arc::new(s); }
        if key == "voice" && value == "0" { os::hush(); }
        if key.starts_with("svc:") { self.view_services(false); }
        Ok(self.settings())
    }
    fn allows(&self, kind: &str, level: &str) -> bool { use chrono::Timelike; let t = chrono::Local::now(); self.set().allows(kind, level, t.hour() * 60 + t.minute()) }
    /// 不受通知規則限制的測試通知；回傳 webhook 的結果，沒有設定時為 None
    pub fn test_note(&self) -> Option<Result<(), String>> {
        let (title, detail) = ("NetWatch 測試通知", "看到這則訊息代表通知設定正常。");
        (self.notify)(Note::Event { level: "good".into(), title: title.into(), detail: detail.into() });
        let s = self.set();
        Some(s.webhook(&self.cfg)).filter(|u| !u.is_empty()).map(|u| Self::hook(u, title, detail))
    }
    fn hook(u: &str, title: &str, detail: &str) -> Result<(), String> { let t = format!("{title}\n{detail}"); crate::util::post_json(u, &json!({ "content": t, "text": t })) }

    /// 一律記錄；是否通知依類別與勿擾時段決定
    fn emit(&self, kind: &str, level: &str, title: &str, detail: &str) {
        self.db.event(level, title, detail);
        log!("[{level}] {title} {detail}");
        if !self.allows(kind, level) { return; }
        (self.notify)(Note::Event { level: level.into(), title: title.into(), detail: detail.into() });
        self.speak(title, detail);
        let s = self.set();
        if !s.webhook(&self.cfg).is_empty() {
            let (u, title, detail) = (s.webhook(&self.cfg).to_string(), title.to_string(), detail.to_string());
            std::thread::spawn(move || if let Err(e) = Self::hook(&u, &title, &detail) { log!("webhook 失敗：{e}") });
        }
    }
    fn emit_all(&self, kind: &str, alerts: Vec<Alert>) { for (l, t, d) in alerts { self.emit(kind, l, &t, &d); } }

    // ---------- 探測 ----------
    fn target_ip(&self, t: &Target) -> Option<String> {
        { let m = lock(&self.m); if let Some(ip) = m.ips.get(&t.id) && now() - m.resolved.get(&t.id).unwrap_or(&0) < 600_000 { return Some(ip.clone()); } }
        let got = probes::resolve_host(&t.host);
        let mut m = lock(&self.m);
        m.resolved.insert(t.id.clone(), now());
        if let Some(ip) = got && m.ips.insert(t.id.clone(), ip.clone()).as_ref() != Some(&ip) { self.db.set("ips", &m.ips); }
        m.ips.get(&t.id).cloned() // 解析失敗沿用舊 IP，讓 DNS 問題不會被當成斷線
    }
    fn quiet(&self) -> bool { self.lab.quiet.load(std::sync::atomic::Ordering::SeqCst) }
    fn probe_round(&self) {
        if self.quiet() { return; }
        let (t0, net) = (now(), self.db.net());
        let (gw, rows, mine) = std::thread::scope(|s| {
            let g = s.spawn(|| { let ip = os::default_gateway(); (ip.map(|i| i.to_string()), ip.map(|i| os::echo(i, 128, 1500).is_some_and(|e| e.end))) });
            let my = s.spawn(|| self.probe_mine());
            let rows = par(&self.targets, |t| (t.id.as_str(), self.target_ip(t).map_or(Probe { rtt: None, sent: 2, lost: 2 }, |ip| probes::probe_target(&ip, t.port.unwrap_or(443)))));
            (g.join().unwrap_or_default(), rows, my.join().unwrap_or_default())
        });
        // 電腦睡眠後喚醒會讓整回合假性逾時，直接捨棄
        if now() - t0 > 60_000 { return log!("探測回合過久（可能剛從睡眠喚醒），捨棄"); }
        if self.db.net() != net || self.quiet() { return; } // 量測中途換了網路，或開始測速
        let mut rows = rows;
        rows.extend(mine.iter().map(|(id, p)| (id.as_str(), p.clone())));
        { let mut m = lock(&self.m); m.gateway = gw; for (id, r) in &rows { if r.rtt.is_none() { m.resolved.remove(*id); } } }
        self.db.add_probes(t0, &rows);
        self.evaluate();
        self.mine_alerts();
    }
    fn resolver_ip(&self, r: &Resolver) -> Option<String> {
        if r.ip.is_some() { return r.ip.clone(); }
        if let Some(ip) = lock(&self.m).auth.get(&r.id) { return Some(ip.clone()); }
        let ip = probes::resolve_host(r.host.as_deref()?)?;
        lock(&self.m).auth.insert(r.id.clone(), ip.clone());
        Some(ip)
    }
    fn dns_round(&self) {
        if self.quiet() { return; }
        let (t0, net, list) = (now(), self.db.net(), self.resolvers());
        let rows = par(&list, |r| {
            let miss = || probes::DnsRow { total: 1, failed: vec![r.zone.clone()], ..Default::default() };
            let ip = self.resolver_ip(r);
            (r.id.as_str(), if r.group != "auth" { ip.map_or_else(miss, |ip| probes::probe_resolver(&ip, &self.cfg.dns.domains)) } else { ip.map_or_else(miss, |ip| probes::probe_authoritative(&ip, &r.zone)) })
        });
        if now() - t0 > 60_000 || self.db.net() != net || self.quiet() { return; }
        self.db.add_dns(t0, &rows);
        self.evaluate();
    }
    fn baselines(&self) {
        let mine = self.mine();
        let b = self.targets.iter().map(|t| &t.id).chain(mine.iter().map(|t| &t.id)).map(|id| (id.clone(), self.db.probe_baseline(id))).collect();
        let d = self.resolvers().iter().map(|r| (r.id.clone(), self.db.dns_baseline(&r.id))).collect();
        let mut m = lock(&self.m);
        (m.base, m.dns_base) = (b, d);
    }

    // ---------- 判讀 ----------
    fn data(m: &Mem, k: &str) -> Option<Arc<Value>> { m.src.get(k)?.data.clone() }
    fn evaluate(&self) {
        // 只看最近的資料，避免重啟後拿停機前的結果來判斷
        let list = self.resolvers();
        let (since, dsince) = (now() - self.set().probe(&self.cfg) as i64 * 12_000, now() - self.cfg.dns_interval_sec as i64 * 6_000);
        let mut m = lock(&self.m);
        let zero = Baseline::default();
        let regions: Vec<_> = self.cfg.regions.iter().map(|r| {
            let ts: Vec<_> = r.targets.iter().map(|t| (t, an::evaluate_target(&self.db.recent_probes(&t.id, since), m.base.get(&t.id).unwrap_or(&zero)))).collect();
            (r, an::evaluate_region(&ts.iter().map(|t| t.1.state).collect::<Vec<_>>()), ts)
        }).collect();
        let dns: Vec<_> = list.iter().map(|r| (r, an::evaluate_dns(&self.db.recent_dns(&r.id, dsince), m.dns_base.get(&r.id).unwrap_or(&zero)))).collect();
        let faults: Vec<_> = Self::data(&m, "faults").iter().flat_map(|d| arr(&d["faults"])).filter(|f| f["domestic"] != true)
            .map(|f| an::Fault { label: f["code"].as_str().unwrap_or(st(f, "name")).into(), regions: arr(&f["regions"]).iter().filter_map(|x| Some(x.as_str()?.into())).collect() }).collect();
        let v = an::diagnose(&regions.iter().map(|(r, s, _)| an::Reg { id: &r.id, name: &r.name, domestic: r.domestic, state: s }).collect::<Vec<_>>(),
            &dns.iter().map(|(r, e)| an::Dn { name: &r.name, group: &r.group, system: r.system, state: e.state }).collect::<Vec<_>>(), m.gateway.1, &faults);
        let v = if os::online() { v } else { an::Verdict { level: "warning", title: "手機目前沒有網路".into(), detail: "連上 Wi-Fi 或行動網路後會自動繼續監測。".into() } };
        let with = |a: Value, b: Value| { let (Value::Object(mut a), Value::Object(b)) = (a, b) else { unreachable!() }; a.extend(b); Value::Object(a) };
        let state = json!({ "at": now(), "verdict": v, "gateway": { "ip": m.gateway.0, "ok": m.gateway.1 },
            "regions": regions.iter().map(|(r, s, ts)| json!({ "id": r.id, "name": r.name, "domestic": r.domestic, "state": s,
                "targets": ts.iter().map(|(t, e)| with(json!({ "id": t.id, "name": t.name, "icon": logo(t.icon.as_deref()), "host": t.host, "ip": m.ips.get(&t.id) }), json!(e))).collect::<Vec<_>>() })).collect::<Vec<_>>(),
            "dns": dns.iter().map(|(r, e)| with(json!({ "id": r.id, "name": r.name, "ip": r.ip.as_ref().or(m.auth.get(&r.id)).map(|i| bare(i)), "group": r.group, "icon": logo(r.icon.as_deref()), "system": r.system }), json!(e))).collect::<Vec<_>>() });
        let mut state = state;
        state["mine"] = json!(self.mine_view(&m, since));
        m.state = state;
        (self.notify)(Note::Status { level: v.level.into(), title: v.title.clone() });

        // 連續兩次相同結論才記為事件，過濾瞬間抖動
        if v.level == "learning" || !os::online() { return; }
        let mut since = m.good_since;
        let settled = an::settled(m.last.level.as_deref(), v.level, &mut since, now());
        m.good_since = since;
        if !settled { m.pending = Some(v.title); return; }
        if m.last.title.as_ref() == Some(&v.title) { m.pending = None; return; }
        if m.pending.as_ref() != Some(&v.title) { m.pending = Some(v.title); return; }
        let tell = m.last.level.is_some() || rank(v.level) > 0;
        let after = m.last.level.as_deref() == Some("warning") && v.level == "good";
        m.last = Last { level: Some(v.level.into()), title: Some(v.title.clone()) };
        m.pending = None;
        self.db.set("last", &m.last);
        drop(m);
        if tell { self.emit("net", v.level, &v.title, &if after { format!("已連續 {} 分鐘正常。{}", an::SETTLE / 60_000, v.detail) } else { v.detail }); }
    }

    // ---------- 路由 ----------
    fn hop_info(&self, ip: &str) -> HopInfoView {
        if !routes::is_public(ip) { return Default::default(); }
        let old = lock(&self.m).hops.get(ip).cloned();
        let i = match old {
            Some(c) if now() - c.ts < 30 * DAY => c,
            old => match routes::lookup_hop(ip) { Some(x) => { lock(&self.m).hops.insert(ip.into(), x.clone()); x } None => match old { Some(c) => c, None => return Default::default() } },
        };
        HopInfoView { org: routes::org_of(i.asn, i.org.as_deref(), i.host.as_deref()), place: routes::locate(i.host.as_deref(), i.asn).unwrap_or_default(), host: i.host, asn: i.asn }
    }
    /// 依雲端業者公布的清單查詢位址；清單更新後才重新整理
    fn cloud(&self, ip: &str, asn: Option<u32>) -> cloud::Found { self.with_nets(|n| n.find(ip, asn)) }
    fn region(&self, ip: &str) -> Option<String> { self.with_nets(|n| n.region(ip).map(str::to_string)) }
    fn with_nets<R>(&self, f: impl FnOnce(&cloud::Nets) -> R) -> R {
        let d = Self::data(&lock(&self.m), "clouds");
        let mut n = lock(&self.nets);
        if let Some(d) = d && !n.0.as_ref().is_some_and(|o| Arc::ptr_eq(o, &d)) { *n = (Some(d.clone()), cloud::Nets::new(&d)); }
        f(&n.1)
    }
    /// 追蹤一次並附上電信商與地點；斷線而沒有任何公開節點時回傳 None
    fn trace_path(&self, ip: &str, max: u8, owner: Option<&str>, passes: u32) -> Option<Path> {
        let mut r = routes::trace(ip, max, passes);
        // 連得上卻沒有任何公開節點回應：可能剛被限流，也有線路在靜置後會先丟掉幾秒的 ping。
        // 每秒 ping 一次，等到有回應再追蹤一次
        if routes::is_public(ip) && !r.hops.iter().any(|h| routes::is_public(&h.1)) && par(&[443, 80, 53], |x| probes::tcp_connect(ip, *x).is_some()).contains(&true) {
            let awake = ip.parse().is_ok_and(|to| (0..20).any(|_| os::echo(to, 128, 700).is_some() || { std::thread::sleep(std::time::Duration::from_millis(300)); false }));
            if awake { r = routes::trace(ip, max, passes.min(2)); }
        }
        let hops = par(&r.hops, |(ttl, h)| {
            let i = self.hop_info(h);
            Hop { ttl: *ttl, ip: h.clone(), org: if h == ip && owner.is_some() { owner.map(Into::into) } else { i.org }, city: i.place.city, cc: i.place.cc, at: i.place.at, host: i.host }
        });
        let public: Vec<Hop> = hops.iter().filter(|h| routes::is_public(&h.ip)).cloned().collect();
        if public.is_empty() && (hops.is_empty() || routes::is_public(ip)) { return None; } // 目的地在區網內時，本來就不會有公開節點
        let (segments, sig) = routes::summarize(&public);
        Some(Path { ip: ip.into(), reached: r.reached, max: hops.last()?.ttl.saturating_add(4).min(30), hops, segments, sig })
    }
    fn route_round(&self) {
        let net = self.db.net();
        let every = self.set().route(&self.cfg) * 60_000;
        if every <= 0 { return; }
        let home: HashSet<&str> = self.cfg.regions.iter().filter(|r| r.domestic).map(|r| r.id.as_str()).collect();
        let intl: Vec<&Target> = self.targets.iter().filter(|t| !home.contains(t.region.as_str())).collect();
        let mut changed = vec![];
        for t in &intl {
            let (ip, old) = { let m = lock(&self.m); (m.ips.get(&t.id).cloned(), m.routes.get(&t.id).cloned()) };
            // 發現疑似改道時不等下一個週期，盡快複查
            let Some(ip) = ip.filter(|_| old.as_ref().is_none_or(|o| o.state.pending.is_some() || now() - o.at >= every)) else { continue };
            let Some(p) = self.trace_path(&ip, old.as_ref().map_or(30, |o| o.max), None, 2) else { continue }; // 斷線中，沒有可比對的路徑
            if self.db.net() != net { return; }
            let (mut state, change) = routes::update_route(old.as_ref().map(|o| &o.state), &p.sig, now());
            let stable = reroute::track(old.as_ref(), &mut state, change.is_some(), &p.segments);
            lock(&self.m).routes.insert(t.id.clone(), RouteRec { at: now(), ip, reached: p.reached, max: p.max, hops: p.hops, segments: p.segments, state, stable });
            if let Some(c) = change { changed.push((*t, c)); }
        }
        { let mut m = lock(&self.m); m.routes.retain(|id, _| intl.iter().any(|t| &t.id == id)); self.db.set(&self.db.key("routes"), &m.routes); self.db.set("hops", &m.hops); }
        if changed.is_empty() { return; }
        let name = |t: &Target| format!("{}（{}）", self.cfg.regions.iter().find(|r| r.id == t.region).map_or("", |r| &r.name), t.name);
        let title = if changed.len() == 1 { format!("往{}的路由改變", name(changed[0].0)) } else { format!("{} 個海外端點的路由改變", changed.len()) };
        let detail = changed.iter().map(|(t, c)| format!("{}原本 {}；現在 {}", if changed.len() > 1 { format!("{}：", t.name) } else { String::new() }, routes::describe(&c.from), routes::describe(&c.to))).collect::<Vec<_>>().join("。") + "。";
        self.emit("route", "warning", &title, &detail);
    }

    // ---------- 對外 DNS 的機房與路徑 ----------
    fn ext_dns(&self) -> Vec<Resolver> { self.resolvers().iter().filter(|r| r.group != "system" || r.ip.as_ref().is_some_and(|i| !i.contains(':') && routes::is_public(i))).cloned().collect() }
    /// 業者沒有自報機房時，採用設定檔註明的所在國家
    fn dns_site(&self, r: &Resolver) -> Option<dnspath::Site> {
        let s = dnspath::find_site(r);
        if s.as_ref().is_some_and(|s| s.cc.is_some()) || r.site.is_none() { s } else { Some(dnspath::Site { cc: r.site.clone(), ..Default::default() }) }
    }
    fn dns_path_round(&self) {
        let net = self.db.net();
        let every = self.set().route(&self.cfg) * 60_000;
        if every <= 0 { return; }
        for r in &self.ext_dns() {
            let old = lock(&self.m).dns_paths.get(&r.id).cloned();
            let Some(ip) = self.resolver_ip(r).filter(|i| !i.contains(':') && old.as_ref().is_none_or(|o| o.site.pending.is_some() || now() - o.at >= every)) else { continue };
            let (site, p) = std::thread::scope(|s| { let h = s.spawn(|| self.dns_site(r)); let p = self.trace_path(&ip, old.as_ref().map_or(30, |o| o.max), r.org.as_deref(), 2); (h.join().ok().flatten(), p) });
            let Some(p) = p else { continue };
            if self.db.net() != net { return; }
            let (site, change) = dnspath::update_site(old.as_ref().map(|o| &o.site), site, now());
            { let mut m = lock(&self.m); m.dns_paths.insert(r.id.clone(), DnsRec { at: now(), max: p.max, reached: p.reached, segments: p.segments, site }); self.db.set(&self.db.key("dnsPaths"), &m.dns_paths); }
            if let Some((a, b)) = change {
                let (n, home) = (|s: &dnspath::Site| s.place().name().unwrap_or_default(), b.cc.as_deref() == Some("tw"));
                self.emit("dns", if home { "good" } else { "warning" }, &format!("{} DNS 改由{}的機房服務", r.name, n(&b)), &format!("原本在{}。{}", n(&a), if home { "查詢不必再出國。" } else { "查詢會經過國際線路，回應可能變慢。" }));
            }
        }
        let keep: HashSet<String> = self.ext_dns().into_iter().map(|r| r.id).collect();
        let mut m = lock(&self.m);
        m.dns_paths.retain(|id, _| keep.contains(id));
        self.db.set("hops", &m.hops);
    }
    fn cables_for(m: &Mem, segs: &[Segment], place: Option<&str>, dest: Option<&str>) -> dnspath::Cables {
        let cut = Self::data(m, "faults").iter().flat_map(|d| arr(&d["faults"])).filter(|f| f["kind"] == "cut").filter_map(|f| Some(f["mapId"].as_str()?.to_string())).collect();
        dnspath::possible_cables(segs, place, dest, Self::data(m, "cables").as_ref().map_or(&[], |d| arr(&d["cables"])), &cut)
    }

    // ---------- 常用服務 ----------
    fn view_services(&self, alert: bool) {
        let (t, official) = (now(), lock(&self.m).official.clone());
        let since = t - (self.set().service(&self.cfg) as i64 * 12_000).max(if os::MOBILE { 3_600_000 } else { 0 }); // 手機在背景每 15 分鐘才查一次
        let (mut view, mut seen) = (vec![], vec![]);
        let list = self.services();
        for s in &list {
            let rows = self.db.recent_svc(&s.id, since);
            let probe = services::evaluate_service(&rows, &self.db.svc_baseline(&s.id));
            let o = s.official.as_ref().and_then(|_| official.get(&s.id)).filter(|o| t - o.at < 1_800_000).cloned();
            let (state, label) = services::combine(probe.state, o.as_ref().map(|o| o.level.as_str()));
            view.push(json!({ "id": s.id, "name": s.name, "icon": logo(s.icon.as_deref().or(Some(&s.id))), "group": s.group, "host": s.host, "probe": probe, "official": o,
                "officialUrl": s.official.as_ref().map(|o| &o.url), "scope": s.official.as_ref().and_then(|o| o.scope.as_ref()), "state": state, "label": label,
                "last": rows.first().map(|r| json!({ "at": r.ts, "status": r.status, "err": r.err, "dns": r.dns, "tcp": r.tcp, "tls": r.tls, "ttfb": r.ttfb, "total": r.total })), "bins": self.db.svc_bins(&s.id, t - DAY, 1_800_000, 48) }));
            seen.push(Seen { id: s.id.clone(), name: s.name.clone(), probe, official: o, state, label });
        }
        let mut m = lock(&self.m);
        (m.svc_view, m.local_fault) = (view, services::local_fault(&seen));
        if !alert { return; }
        let (alerts, next) = services::diff_alerts(&m.svc_alerts, &seen);
        if next != m.svc_alerts { self.db.set("svcAlerts", &next); m.svc_alerts = next; }
        drop(m);
        self.emit_all("svc", alerts);
    }
    fn service_round(&self) {
        if self.quiet() { return; }
        let (t0, net, mut rows) = (now(), self.db.net(), vec![]);
        // 分批進行，避免同時建立大量連線而干擾延遲量測
        let list = self.services();
        for b in list.chunks(7) { rows.extend(par(b, |s| (s.id.as_str(), services::visit(&s.host, s.path.as_deref().unwrap_or("/"), secs(8), false).row))); }
        if now() - t0 > 90_000 || self.db.net() != net || self.quiet() { return; }
        self.db.add_svc(t0, &rows);
        self.view_services(true);
    }

    // ---------- 到服務的路徑 ----------
    /// DNS 與服務共用；DNS 的代號加上 dns: 避免同名。一次只追蹤一個，結果保留 5 分鐘；連續點選時只追蹤最後一個
    pub fn service_path(&self, id: &str, fresh: bool) -> Option<Value> {
        let dns = id.strip_prefix("dns:").and_then(|d| self.ext_dns().into_iter().find(|r| r.id == d));
        let svc = self.cfg.services.iter().find(|s| s.id == id);
        let target = id.strip_prefix("ip:");
        if dns.is_none() && svc.is_none() && target.is_none() { return None; }
        let asked = now();
        *lock(&self.svc_want) = id.into();
        let cached = |after: i64| lock(&self.svc_cache).get(id).filter(|v| v["at"].as_i64().unwrap_or(0) >= after).cloned();
        // 剛追蹤完又重按時沿用結果，避免封包太密集被路由器限流
        let hit = if fresh { cached(asked - 20_000).filter(|v| v.get("error").is_none()) } else { cached(asked - 300_000) };
        let mut r = match hit {
            Some(r) => r,
            None => {
                let _one = lock(&self.svc_run);
                if let Some(r) = cached(asked) { r }
                else if *lock(&self.svc_want) != id { json!({ "id": id, "error": "已改為追蹤其他目的地，請重新追蹤" }) }
                else { let r = self.trace_to(id, dns.as_ref(), svc.map(|s| (s.host.as_str(), s.path.as_deref().unwrap_or("/"))), target); let mut c = lock(&self.svc_cache); c.retain(|_, v| now() - v["at"].as_i64().unwrap_or(0) < 300_000); c.insert(id.into(), r.clone()); r }
            }
        };
        if r.get("error").is_none() {
            let segs: Vec<Segment> = serde_json::from_value(r["segments"].clone()).unwrap_or_default();
            let c = Self::cables_for(&lock(&self.m), &segs, r["place"]["cc"].as_str(), None);
            r["cables"] = json!(c);
        }
        Some(r)
    }
    fn trace_to(&self, id: &str, dns: Option<&Resolver>, svc: Option<(&str, &str)>, target: Option<&str>) -> Value {
        let host = svc.map(|s| s.0).or(target);
        let fail = |e: &str| json!({ "id": id, "at": now(), "host": host, "error": e });
        let v = svc.map(|(h, p)| services::visit(h, p, secs(6), true)).unwrap_or_default();
        let Some(ip) = (if let Some(t) = target { if t.parse::<std::net::Ipv4Addr>().is_ok() { Some(t.to_string()) } else { probes::resolve_host(t) } } else { dns.map_or(v.ip, |r| self.resolver_ip(r)) }) else { return fail("查不到位址，可能是 DNS 或本機網路有問題") };
        if ip == blocking::BLOCK_IP.to_string() { return fail("網域遭 DNS 封鎖，沒有連到真正的服務"); }
        let (p, mut own, at) = std::thread::scope(|s| {
            let (o, d) = (s.spawn(|| self.hop_info(&ip)), s.spawn(|| dns.and_then(|r| self.dns_site(r))));
            (self.trace_path(&ip, 30, dns.and_then(|r| r.org.as_deref()), 3), o.join().unwrap_or_default(), d.join().ok().flatten())
        });
        let Some(p) = p else { return fail(if routes::is_public(&ip) && par(&[443, 80, 53], |x| probes::tcp_connect(&ip, *x).is_some()).contains(&true) { "目的地連得上，但沒有節點回應追蹤，可能被途中的路由器或防火牆擋下，也可能只是暫時的，可以稍後再試" } else if routes::is_public(&ip) { "沒有任何節點回應，請確認網路連線" } else { "區網內的這個位址沒有回應，可能不存在、關機或擋下追蹤" }) };
        let rtt = par(&p.hops, |h| routes::ping_ms(&h.ip));
        // 自行輸入的目的地沒有網頁檢查可參考，不回應追蹤時改試常見連接埠
        let connected = if target.is_some() { p.reached || par(&[443, 80, 53, 22], |x| probes::tcp_connect(&ip, *x).is_some()).contains(&true) } else { v.responded };
        let c = self.cloud(&ip, own.asn);
        if own.place.cc.is_none() && let Some(x) = c.place { own.place = x; }
        let own_site = || own.place.cc.is_some().then(|| dnspath::Site { code: None, city: own.place.city.clone(), cc: own.place.cc.clone(), at: own.place.at });
        let site = if dns.is_some() { at.filter(|s| s.cc.is_some()) } else { dnspath::edge_site(&v.headers, own.host.as_deref()).or_else(own_site) };
        let place = site.map(|s| json!({ "name": s.place().name().or(s.code), "cc": s.cc, "at": s.at }));
        let hops: Vec<_> = p.hops.iter().zip(rtt).map(|(h, ms)| json!({ "ttl": h.ttl, "ip": h.ip, "host": h.host, "org": h.org, "icon": logo(h.org.as_deref().and_then(|o| get(T::ORG_ICON, o))),
            "place": routes::Place { city: h.city.clone(), cc: h.cc.clone(), at: None }.name(), "cc": h.cc, "at": h.at, "ms": ms, "local": !routes::is_public(&h.ip), "end": h.ip == ip })).collect();
        json!({ "id": id, "at": now(), "host": host, "ip": p.ip, "connected": connected, "reached": p.reached, "segments": seg_view(&p.segments), "place": place, "entry": c.entry, "org": own.org, "icon": logo(own.org.as_deref().and_then(|o| get(T::ORG_ICON, o))), "hops": hops })
    }

    // ---------- 流量 ----------
    fn usage_round(&self) {
        let c = os::read_counters();
        let mut m = lock(&self.m);
        let Some(c) = c else { m.rates.clear(); if let Some(u) = &mut m.usage { u.rate = None; } return };
        let u = traffic::add_usage(m.usage.as_ref(), &c, now(), &chrono::Local::now().format("%Y-%m-%d").to_string());
        if let Some(r) = &u.rate { m.rates.push_back([r.rx, r.tx]); if m.rates.len() > 60 { m.rates.pop_front(); } }
        if u.at / 60_000 != m.usage.as_ref().map_or(0, |p| p.at / 60_000) { self.db.set("usage", &u); }
        m.usage = Some(u);
    }

    // ---------- DNS 封鎖 ----------
    fn block_round(&self) {
        let tw: Vec<_> = self.checkers.iter().filter(|r| r.group == "tw").cloned().collect();
        let round = blocking::check_platforms(&self.cfg.blocking.platforms, &tw, &blocking::ask);
        let mut m = lock(&self.m);
        let (next, alerts) = blocking::update_blocks(&m.blocks, &round, now());
        if next != m.blocks { self.db.set("blocks", &next); m.blocks = next; }
        m.block_view = json!({ "at": now(), "platforms": round.iter().map(|c| { let b = m.blocks.get(&c.p.domain); json!({ "name": c.p.name, "domain": c.p.domain, "icon": logo(c.p.icon.as_deref()), "by": c.by, "answered": c.answered, "total": c.total, "since": b.map(|b| b.since), "state": if b.is_some() { "down" } else if c.answered > 0 { "ok" } else { "learning" } }) }).collect::<Vec<_>>() });
        drop(m);
        self.emit_all("block", alerts);
    }
    pub fn check_domain(&self, d: &str) -> Value {
        let rows = blocking::check_domain(d, &self.checkers, &blocking::ask);
        let (state, text) = blocking::judge(&rows);
        json!({ "domain": d, "rows": rows, "state": state, "text": text, "listed": self.db.find_block(&blocking::parents(d)) })
    }

    // ---------- 外部來源 ----------
    fn stale(&self, k: &str, age: i64) -> bool { lock(&self.m).src.get(k).is_none_or(|s| s.data.is_none() || now() - s.ts.unwrap_or(0) > age) }
    /// 成功時回傳（舊資料、新資料）；失敗時保留舊資料
    fn refresh(&self, k: &'static str, f: impl FnOnce() -> Result<Value, String>) -> Option<(Option<Arc<Value>>, Arc<Value>)> {
        match f() {
            Ok(v) => {
                self.db.set(&format!("src:{k}"), &v);
                let v = Arc::new(v);
                let old = lock(&self.m).src.insert(k, Src { data: Some(v.clone()), ts: Some(now()), error: None });
                Some((old.and_then(|o| o.data), v))
            }
            Err(e) => { log!("來源 {k} 更新失敗：{e}"); lock(&self.m).src.entry(k).or_default().error = Some(e); None }
        }
    }
    /// 極光分布約 900 KB，有人要看時才抓，半小時內不重抓
    pub fn aurora(&self, auto: bool) -> Value {
        static ONE: Mutex<()> = Mutex::new(());
        let _g = lock(&ONE);
        if self.stale("aurora", 1_800_000) && os::online() && !(auto && os::metered()) { self.refresh("aurora", skywx::fetch_aurora); }
        let m = lock(&self.m);
        let s = m.src.get("aurora");
        json!({ "error": s.and_then(|s| s.error.clone()), "data": s.and_then(|s| s.data.as_deref()) })
    }
    /// 颱風路徑；已結束的只抓一次
    pub fn storm(&self, id: i64) -> Result<Value, String> {
        let d = Self::data(&lock(&self.m), "storms").ok_or("尚未取得颱風清單")?;
        let s = arr(&d["list"]).iter().find(|s| s["id"] == id).ok_or("沒有這個颱風")?;
        if s["on"] == true { if let Some(t) = d["tracks"].get(id.to_string()) { return Ok(t.clone()); } }
        let key = format!("storm:{id}");
        if let Some((v, _)) = self.db.get::<Value>(&key) { return Ok(v); }
        let v = skywx::fetch_track(id)?;
        if s["on"] != true && now() - s["to"].as_i64().unwrap_or(0) > 7 * DAY { self.db.set(&key, &v); }
        Ok(v)
    }
    /// 衛星軌道：有人要看時才抓，一天一次。對方拒絕後 2 小時內不再嘗試；auto 為自動播放，行動數據下不抓
    /// 在背景下載，busy 表示還在下載；有舊資料時先回傳舊的
    pub fn sats(self: &Arc<Self>, auto: bool) -> Value {
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        static BUSY: AtomicBool = AtomicBool::new(false);
        let wait = self.db.get::<i64>("sats:wait").map_or(0, |x| x.0);
        let old = Self::data(&lock(&self.m), "sats").is_some_and(|d| !d["tw"].is_string()); // 2.18.0 存下的資料沒有台灣的衛星
        if (old || self.stale("sats", DAY)) && now() > wait && os::online() && !(auto && os::metered()) && !BUSY.swap(true, SeqCst) {
            let e = self.clone();
            std::thread::spawn(move || {
                struct Done;
                impl Drop for Done { fn drop(&mut self) { BUSY.store(false, SeqCst); } }
                let _d = Done;
                e.refresh("sats", sources::fetch_sats);
                let bad = lock(&e.m).src.get("sats").and_then(|s| s.error.clone());
                if let Some(x) = bad { e.db.set("sats:wait", &(now() + if x.starts_with("HTTP") || x.starts_with("格式") { DAY / 12 } else { 120_000 })); }
            });
        }
        let busy = BUSY.load(SeqCst);
        let m = lock(&self.m);
        let s = m.src.get("sats");
        json!({ "busy": busy, "ts": s.and_then(|s| s.ts), "error": s.and_then(|s| s.error.clone()).filter(|_| !busy), "data": s.and_then(|s| s.data.as_deref()) })
    }
    fn refresh_faults(&self) {
        let cables = Self::data(&lock(&self.m), "cables");
        let got = self.refresh("faults", || {
            let mut d = sources::fetch_faults()?;
            for f in d["faults"].as_array_mut().into_iter().flatten() {
                let c = cables.as_ref().and_then(|c| arr(&c["cables"]).iter().find(|c| c["id"].is_string() && c["id"] == f["mapId"]));
                let at = c.and_then(|c| sources::locate_fault(st(f, "detail"), &c["lines"], sources::segment_filter(st(f, "name"))));
                let regions = if f["domestic"] == true { json!([]) } else if let Some(c) = c { c["regions"].clone() } else if f["code"] == "APCN-2" { json!(APCN2) } else { json!([]) };
                (f["at"], f["regions"]) = (json!(at), regions);
            }
            Ok(d)
        });
        let Some((Some(prev), next)) = got else { return };
        let (added, removed, changed) = sources::diff_faults(arr(&prev["faults"]), arr(&next["faults"]));
        for f in added { self.emit("cable", "serious", &format!("新增海纜障礙：{}", st(f, "name")), &format!("{} {}。預計修復：{}", st(f, "since"), st(f, "detail"), st(f, "etaText"))); }
        for f in removed { self.emit("cable", "good", &format!("海纜障礙已自官方清單移除：{}", st(f, "name")), &format!("{} {}", st(f, "since"), st(f, "detail"))); }
        for (f, was) in changed { self.emit("cable", "warning", &format!("預計修復日期變更：{}", st(f, "name")), &format!("{was} 改為 {}（{}）", st(f, "etaText"), st(f, "detail"))); }
    }

    // ---------- 給畫面的資料 ----------
    #[cfg(not(target_os = "android"))]
    pub fn glance(&self) -> Glance {
        let m = lock(&self.m);
        let v = &m.state["verdict"];
        Glance { level: v["level"].as_str().unwrap_or("learning").into(), title: v["title"].as_str().unwrap_or("啟動中").into(),
            regions: arr(&m.state["regions"]).iter().map(|r| (st(r, "id").into(), st(r, "name").replace("台灣境內", "台灣"), r["domestic"] == true,
                match st(r, "state") { "down" => "down", "degraded" => "degraded", _ => "ok" }, arr(&r["targets"]).iter().filter_map(|t| t["rtt"].as_f64()).reduce(f64::min))).collect() }
    }
    #[cfg(not(target_os = "android"))]
    pub fn offer(&self, d: Desk) { let _ = self.desk.set(d); }
    #[cfg(not(target_os = "android"))]
    pub fn set_mini(&self, on: bool) { self.mini_on.store(on, std::sync::atomic::Ordering::SeqCst); }
    /// 這個平台沒有小視窗時回傳 false
    pub fn ask_mini(&self, on: bool) -> bool { self.desk.get().map(|d| (d.mini)(on)).is_some() }
    pub fn ask_full(&self, on: bool) -> bool { self.desk.get().map(|d| (d.full)(on)).is_some() }
    pub fn ask_wall(&self, on: bool) -> bool { self.desk.get().map(|d| (d.wall)(on)).is_some() }
    pub fn ask_update(&self) -> bool { self.new_version().is_some() && self.desk.get().map(|d| (d.update)()).is_some() }
    pub fn state(&self) -> Value {
        let events = self.db.events(60);
        let m = lock(&self.m);
        let data = |k: &str| Self::data(&m, k).map(|d| (*d).clone());
        let src = |k: &str| { let s = m.src.get(k); json!({ "ts": s.and_then(|s| s.ts), "error": s.and_then(|s| s.error.as_ref()) }) };
        let self_update = data("update").and_then(|d| d["version"].as_str().map(str::to_string)).filter(|v| update::newer(v, env!("CARGO_PKG_VERSION"))).map(|v| json!({ "version": v, "url": update::page(&v), "auto": self.desk.get().is_some(), "progress": self.desk.get().map(|d| (d.progress)()) }));
        let mut o = m.state.clone();
        let routes: serde_json::Map<String, Value> = self.targets.iter().filter_map(|t| {
            let r = m.routes.get(&t.id)?;
            let changes: Vec<_> = r.state.changes.iter().take(5).map(|c| json!({ "at": c.at, "from": routes::describe(&c.from), "to": routes::describe(&c.to) })).collect();
            Some((t.id.clone(), json!({ "at": r.at, "reached": r.reached, "segments": seg_view(&r.segments), "cables": Self::cables_for(&m, &r.segments, None, Some(&t.region)), "since": r.state.since, "multi": r.state.multi, "pending": r.state.pending.is_some(), "changes": changes })))
        }).collect();
        let dns_paths: Vec<_> = self.ext_dns().iter().map(|r| {
            let mut v = json!({ "id": r.id, "name": r.name, "icon": logo(r.icon.as_deref()), "ip": r.ip.as_ref().or(m.auth.get(&r.id)), "at": null });
            if let Some(p) = m.dns_paths.get(&r.id) {
                let s = p.site.site.as_ref();
                (v["at"], v["reached"], v["segments"], v["pending"]) = (json!(p.at), json!(p.reached), json!(seg_view(&p.segments)), json!(p.site.pending.is_some()));
                v["place"] = json!(s.map(|s| json!({ "code": s.code, "city": s.city, "cc": s.cc, "at": s.at, "name": s.place().name() })));
                v["cables"] = json!(Self::cables_for(&m, &p.segments, s.and_then(|s| s.cc.as_deref()), None));
            }
            v
        }).collect();
        let cables: Vec<_> = Self::data(&m, "cables").iter().flat_map(|d| arr(&d["cables"])).filter(|c| c["tw"] == true).map(|c| {
            let mut x: serde_json::Map<String, Value> = c.as_object().into_iter().flatten().filter(|(k, _)| *k != "lines").map(|(k, v)| (k.clone(), v.clone())).collect();
            x.insert("cap".into(), capacity(st(c, "id")));
            Value::Object(x)
        }).collect();
        let tpix = m.src.get("tpix");
        let tp = tpix.and_then(|s| s.data.as_ref().map(|d| { let mut d = (**d).clone(); d["page"] = json!(traffic::PAGE); d["error"] = json!(s.error); d }));
        let pc = m.usage.as_ref().map(|u| json!({ "rate": u.rate, "rx": u.rx, "tx": u.tx, "from": u.from, "name": u.name, "recent": m.rates }));
        let mut blocking = m.block_view.clone();
        (blocking["list"], blocking["listSrc"]) = (json!(data("blocklist")), src("blocklist"));
        for (k, v) in [
            ("version", json!(env!("CARGO_PKG_VERSION"))), ("now", json!(now())), ("interval", json!(self.set().probe(&self.cfg))), ("events", json!(events)),
            ("faults", json!(data("faults"))), ("maintenance", json!(data("maintenance"))), ("ioda", json!(data("ioda"))), ("outages", json!(data("outages"))), ("space", json!(data("space"))), ("storms", json!(data("storms"))), ("hosting", json!(data("hosting"))), ("routes", Value::Object(routes)), ("blocking", blocking), ("dnsPaths", json!(dns_paths)),
            ("traffic", json!({ "tpix": tp, "tpixError": tpix.and_then(|s| s.error.as_ref()), "pc": pc })), ("services", json!(m.svc_view)), ("localFault", json!(m.local_fault)), ("cables", json!(cables)),
            ("sources", json!({ "faults": src("faults"), "maintenance": src("maintenance"), "ioda": src("ioda"), "outages": src("outages"), "space": src("space"), "storms": src("storms"), "hosting": src("hosting"), "cables": src("cables") })), ("mobile", mobile()), ("update", json!(self_update)), ("wall", json!(on_desk())), ("mini", json!(self.desk.get().map(|_| self.mini_on.load(std::sync::atomic::Ordering::SeqCst)))), ("urls", json!({ "fault": sources::FAULT, "maintenance": sources::MAINTENANCE })),
        ] { o[k] = v; }
        o
    }
    pub fn history(&self, hours: i64) -> Value {
        let h = hours.clamp(1, 720);
        let (bucket, since) = (self.past_probe().max(h * 20_000), now() - h * 3_600_000);
        json!({ "since": since, "bucket": bucket, "series": self.targets.iter().map(|t| &t.id).chain(self.mine().iter().map(|t| &t.id)).map(|id| (id.clone(), Value::Array(self.db.history(id, since, bucket)))).collect::<serde_json::Map<_, _>>() })
    }
    pub fn map(&self) -> Value {
        let d = Self::data(&lock(&self.m), "cables");
        let Some(d) = d else { return json!({ "cables": [], "landings": [] }) };
        json!({ "cables": d["cables"], "landings": arr(&d["landings"]).iter().map(|l| { let mut l = l.clone(); l["region"] = json!(sources::landing_region(&l)); l }).collect::<Vec<_>>() })
    }
    /// 回傳位址與各跳；找不到端點時為 None
    pub fn traceroute(&self, id: &str) -> Option<Value> {
        let ip = self.targets.iter().find(|t| t.id == id).and_then(|t| lock(&self.m).ips.get(&t.id).cloned())?;
        let hops: Vec<_> = routes::traceroute(&ip).into_iter().map(|(n, ms, h)| json!({ "hop": n, "ms": ms, "ip": h })).collect();
        Some(json!({ "ip": ip, "hops": hops }))
    }
}
#[derive(Default)]
struct HopInfoView { asn: Option<u32>, org: Option<String>, host: Option<String>, place: routes::Place }
