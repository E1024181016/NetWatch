//! 使用者自訂的監測目標、歷史統計、一鍵體檢與網速測試
use super::*;
use crate::checkup::{self, Facts, Line, Sample};
use crate::{dnsbest, games, ipv6, speed, stats, webpage};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mine {
    pub id: String, pub name: String, pub host: String,
    /// 有連接埠時以 TCP 握手量測，否則用 ping
    pub port: Option<u16>,
    /// 區網內的目標只在加入時的那個網路監測
    #[serde(default)]
    pub net: Option<String>,
}
const MAX_MINE: usize = 20;
#[derive(Default)]
pub struct Lab {
    pub mine: Mutex<Arc<Vec<Mine>>>,
    down: Mutex<HashSet<String>>,
    /// 測速期間暫停例行量測，避免把自己造成的延遲當成異常
    pub quiet: AtomicBool,
    running: AtomicBool, cancel: AtomicBool,
    check: Mutex<Value>, speed: Mutex<Value>, page: Mutex<Value>, game: Mutex<Value>, dns: Mutex<Value>,
    /// 定期檢查與手動檢查不同時進行
    v6: Mutex<()>, v6_busy: AtomicBool,
    /// 同時選多個國家時依序查詢
    country: Mutex<()>,
    filling: Mutex<HashSet<String>>,
    stats: Mutex<Option<(i64, i64, String, Arc<Value>)>>,
}
impl Lab {
    pub fn load(db: &Db) -> Lab {
        let get = |k| db.get::<Value>(k).map_or(Value::Null, |x| x.0);
        Lab { mine: Mutex::new(Arc::new(db.get("mine").map(|x| x.0).unwrap_or_default())), down: Mutex::new(db.get("mineDown").map(|x| x.0).unwrap_or_default()), check: Mutex::new(get("check")), speed: Mutex::new(get("speed")), page: Mutex::new(get("page")), game: Mutex::new(get("game")), dns: Mutex::new(get("dnsBest")), ..Default::default() }
    }
}
/// 「主機:連接埠」、IP、網域或網址；網址沒寫連接埠時依通訊協定決定
pub fn parse_target(s: &str) -> Result<(String, Option<u16>), &'static str> {
    let s = s.trim();
    let (scheme, rest) = s.split_once("://").map_or(("", s), |x| x);
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    if auth.matches(':').count() != 1 || auth.starts_with('[') {
        let port = match scheme.to_ascii_lowercase().as_str() { "https" => Some(443), "http" => Some(80), _ => None };
        return Ok((routes::clean_target(s)?, port));
    }
    let (h, p) = auth.split_once(':').unwrap_or((auth, ""));
    let port = p.parse::<u16>().ok().filter(|p| *p > 0).ok_or("連接埠應為 1 到 65535")?;
    Ok((routes::clean_target(h)?, Some(port)))
}
fn measure(ip: &str, port: Option<u16>) -> Probe {
    if let Some(p) = port { return probes::probe_target(ip, p); }
    let Ok(ip) = ip.parse() else { return Probe { rtt: None, sent: 2, lost: 2 } };
    let v: Vec<_> = (0..2).filter_map(|_| os::echo(ip, 128, 1500).filter(|e| e.end).map(|e| e.ms as f64)).collect();
    Probe { sent: 2, lost: 2 - v.len() as i64, rtt: v.into_iter().reduce(f64::min) }
}
fn text(s: &Sample) -> String {
    let loss = if s.lost > 0 { format!("，丟包 {}%", (s.loss() * 100.0).round()) } else { String::new() };
    s.ms.map_or("沒有回應".into(), |m| format!("{} ms{loss}", if m < 10.0 && m.fract() != 0.0 { format!("{m:.1}") } else { m.round().to_string() }))
}
fn mbps(b: f64) -> String { let m = b / 1e6; if m < 10.0 { format!("{m:.1} Mbps") } else { format!("{} Mbps", m.round()) } }
/// 工作結束或出錯時解除占用
struct Free<'a>(&'a Lab);
impl Drop for Free<'_> { fn drop(&mut self) { self.0.quiet.store(false, SeqCst); self.0.running.store(false, SeqCst); } }

impl Engine {
    // ---------- 自訂目標 ----------
    pub(super) fn mine(&self) -> Arc<Vec<Mine>> { lock(&self.lab.mine).clone() }
    pub(super) fn here(&self, t: &Mine) -> bool { t.net.as_ref().is_none_or(|n| *n == self.db.net()) }
    fn mine_ip(&self, t: &Mine) -> Option<String> {
        if t.host.parse::<std::net::Ipv4Addr>().is_ok() { return Some(t.host.clone()); }
        self.target_ip(&Target { id: t.id.clone(), icon: None, name: t.name.clone(), host: t.host.clone(), port: t.port, region: String::new() })
    }
    pub fn add_mine(&self, target: &str, name: &str) -> Result<Value, String> {
        let (host, mut port) = parse_target(target)?;
        let asked = port;
        let full = |l: &[Mine]| if l.len() >= MAX_MINE { Err(format!("最多可加入 {MAX_MINE} 個目標")) } else { Ok(()) };
        full(&self.mine())?;
        let ip = if host.parse::<std::net::Ipv4Addr>().is_ok() { host.clone() } else { probes::resolve_host(&host).ok_or("查不到這個網域的位址")? };
        if ip == blocking::BLOCK_IP.to_string() { return Err("這個網域遭 DNS 封鎖，沒有連到真正的主機".into()); }
        if ip.parse::<std::net::Ipv4Addr>().is_ok_and(|i| i.is_loopback() || i.is_unspecified()) { return Err("這個位址無法監測".into()); }
        // 不回應 ping 的主機改用常見連接埠
        if port.is_none() && measure(&ip, None).rtt.is_none() {
            let ports = [443u16, 80, 22, 53, 3389, 445];
            port = par(&ports, |p| (*p, probes::tcp_connect(&ip, *p).is_some())).into_iter().find(|x| x.1).map(|x| x.0);
        }
        let ok = measure(&ip, port).rtt;
        let name: String = name.trim().chars().take(30).collect();
        let t = Mine { id: format!("my-{}", crate::util::random_hex(4)), name: if !name.is_empty() { name } else if let Some(p) = asked { format!("{host}:{p}") } else { host.clone() }, net: (!routes::is_public(&ip)).then(|| self.db.net()), host, port };
        {
            let mut g = lock(&self.lab.mine);
            full(&g)?;
            if g.iter().any(|x| x.host == t.host && x.port == t.port && x.net == t.net) { return Err("這個目標已經在清單中".into()); }
            let mut l = (**g).clone();
            l.push(t.clone());
            self.db.set("mine", &l);
            *g = Arc::new(l);
        }
        let net = self.db.net();
        if self.here(&t) && net == self.db.net() { self.db.add_probes(now(), &[(t.id.as_str(), measure(&ip, port))]); }
        *lock(&self.lab.stats) = None;
        self.evaluate();
        Ok(json!({ "id": t.id, "ms": ok, "port": t.port }))
    }
    pub fn remove_mine(&self, id: &str) -> bool {
        {
            let mut g = lock(&self.lab.mine);
            if !g.iter().any(|x| x.id == id) { return false; }
            let l: Vec<Mine> = g.iter().filter(|x| x.id != id).cloned().collect();
            self.db.set("mine", &l);
            *g = Arc::new(l);
        }
        self.db.forget(id);
        { let mut d = lock(&self.lab.down); if d.remove(id) { self.db.set("mineDown", &*d); } }
        { let mut m = lock(&self.m); m.resolved.remove(id); m.base.remove(id); if m.ips.remove(id).is_some() { self.db.set("ips", &m.ips); } }
        *lock(&self.lab.stats) = None;
        self.evaluate();
        true
    }
    pub(super) fn probe_mine(&self) -> Vec<(String, Probe)> {
        let list: Vec<Mine> = self.mine().iter().filter(|t| self.here(t)).cloned().collect();
        par(&list, |t| (t.id.clone(), self.mine_ip(t).map_or(Probe { rtt: None, sent: 2, lost: 2 }, |ip| measure(&ip, t.port))))
    }
    pub(super) fn mine_view(&self, m: &Mem, since: i64) -> Vec<Value> {
        self.mine().iter().map(|t| {
            let here = self.here(t);
            let e = an::evaluate_target(&if here { self.db.recent_probes(&t.id, since) } else { vec![] }, m.base.get(&t.id).unwrap_or(&Baseline::default()));
            json!({ "id": t.id, "name": t.name, "host": t.host, "port": t.port, "ip": m.ips.get(&t.id), "local": t.net.is_some(), "away": !here, "state": e.state, "rtt": e.rtt, "loss": e.loss, "baseline": e.baseline, "reason": e.reason })
        }).collect()
    }
    /// 中斷與恢復時各通知一次。自己的網路斷線時已有總結論，不逐一通知
    pub(super) fn mine_alerts(&self) {
        let list = self.mine();
        if list.is_empty() { return; }
        let since = now() - self.set().probe(&self.cfg) as i64 * 12_000;
        let home = arr(&lock(&self.m).state["regions"]).iter().any(|r| r["domestic"] == true && r["state"] == "down");
        let (mut out, mut set) = (vec![], lock(&self.lab.down));
        for t in list.iter().filter(|t| self.here(t) && (!home || t.net.is_some())) {
            let r = self.db.recent_probes(&t.id, since);
            let host = format!("{}{}", t.host, t.port.map_or(String::new(), |p| format!("，連接埠 {p}")));
            if !set.contains(&t.id) && r.len() >= 3 && r[..3].iter().all(|x| x.rtt.is_none()) {
                set.insert(t.id.clone());
                out.push(("serious", format!("{} 連不上", t.name), format!("{host}：連續 3 次沒有回應。")));
            } else if set.contains(&t.id) && r.len() >= 2 && r[..2].iter().all(|x| x.rtt.is_some()) {
                set.remove(&t.id);
                out.push(("good", format!("{} 已恢復", t.name), format!("{host}：目前延遲 {} ms。", r[0].rtt.unwrap_or(0.0).round())));
            }
        }
        if out.is_empty() { return; }
        self.db.set("mineDown", &*set);
        drop(set);
        for (l, t, d) in out { self.emit("mine", l, &t, &d); }
    }

    // ---------- 歷史統計 ----------
    pub fn stats(&self, days: i64) -> Arc<Value> {
        let days = days.clamp(1, self.cfg.retention_days.clamp(1, 31));
        let net = self.db.net();
        // 鎖住快取，同時來的請求等同一份結果
        let mut c = lock(&self.lab.stats);
        if let Some((d, at, n, v)) = &*c && *d == days && *n == net && now() - at < 300_000 { return v.clone(); }
        let off = chrono::Local::now().offset().local_minus_utc() as i64 * 1000;
        let start = (now() + off).div_euclid(DAY) * DAY - off - (days - 1) * DAY;
        let every = if os::MOBILE { 900_000 } else { self.past_probe() };
        let one = |id: &str, name: &str, icon: Option<&str>, group: &str| {
            let mut v = json!(stats::summarize(&self.db.probe_rows(id, start), start, days as usize, every));
            (v["id"], v["name"], v["icon"], v["group"]) = (json!(id), json!(name), json!(logo(icon)), json!(group));
            v
        };
        let mut items: Vec<Value> = self.mine().iter().filter(|t| self.here(t)).map(|t| one(&t.id, &t.name, None, "我的目標")).collect();
        for r in &self.cfg.regions { for t in &r.targets { items.push(one(&t.id, &t.name, t.icon.as_deref(), &r.name)); } }
        let v = Arc::new(json!({ "at": now(), "start": start, "days": days, "items": items }));
        *c = Some((days, now(), net, v.clone()));
        v
    }

    // ---------- 各國海纜 ----------
    /// 選到哪個國家才查詢，保留 7 天；更新失敗時沿用舊資料。全長要逐條查，先回傳清單再於背景補上
    pub fn country(self: &Arc<Self>, slug: &str) -> Result<Value, String> {
        if !sources::is_country(slug) { return Err("沒有這個國家的資料".into()); }
        let key = format!("cables2:{slug}"); // 2.15.1 起多了登陸站代號
        let fresh = |k: &str, days: i64| self.db.get::<Value>(k).filter(|x| now() - x.1 < days * DAY).map(|x| x.0);
        let v = if let Some(v) = fresh(&key, 7) { v } else {
            let _one = lock(&self.lab.country);
            if let Some(v) = fresh(&key, 7) { v } else {
                let got = (|| {
                    let lands = match fresh("landings", 30) { Some(l) => l, None => { let l = sources::fetch_landings()?; self.db.set("landings", &l); l } };
                    sources::fetch_country(slug, &lands)
                })();
                match got { Ok(v) => { self.db.set(&key, &v); lock(&self.lab.filling).remove(slug); v } Err(e) => { log!("{slug} 的海纜資料更新失敗：{e}"); self.db.get::<Value>(&key).map(|x| x.0).ok_or(e)? } }
            }
        };
        let mut v = v;
        // 上次在補全長時被關閉
        if v["full"] != true && lock(&self.lab.filling).insert(slug.into()) { self.fill_country(key.clone(), v.clone()); }
        for c in v["cables"].as_array_mut().into_iter().flatten() { c["cap"] = capacity(st(c, "id")); }
        Ok(v)
    }

    fn fill_country(self: &Arc<Self>, key: String, mut v: Value) {
        let e = self.clone();
        std::thread::spawn(move || {
            sources::fill_lengths(&mut v);
            e.db.set(&key, &v);
        });
    }

    // ---------- 體檢與測速 ----------
    pub fn lab_view(&self) -> Value {
        json!({ "running": self.lab.running.load(SeqCst), "check": *lock(&self.lab.check), "speed": *lock(&self.lab.speed), "speeds": self.db.get::<Value>("speeds").map_or(json!([]), |x| x.0), "metered": os::metered(), "page": *lock(&self.lab.page), "game": *lock(&self.lab.game), "dns": *lock(&self.lab.dns), "v6": self.v6_view(),
            "games": games::GAMES.iter().map(|g| json!({ "id": g.id, "name": g.name, "note": g.note })).collect::<Vec<_>>(),
            "nodes": speed::NODES.iter().map(|n| json!({ "id": n.id, "name": n.name, "org": n.org, "group": n.group, "up": n.uploads() })).collect::<Vec<_>>() })
    }
    pub fn stop_lab(&self) { self.lab.cancel.store(true, SeqCst); }
    fn begin(self: &Arc<Self>, f: impl FnOnce(&Engine) + Send + 'static) -> bool {
        if !os::online() || self.lab.running.swap(true, SeqCst) { return false; }
        self.lab.cancel.store(false, SeqCst);
        let e = self.clone();
        std::thread::spawn(move || {
            let _free = Free(&e.lab);
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&e))).is_err() {
                for x in [&e.lab.check, &e.lab.speed, &e.lab.page, &e.lab.game, &e.lab.dns] { let mut v = lock(x); if v["running"] == true { *v = json!({ "at": now(), "error": "檢測時發生錯誤，請再試一次" }); } }
            }
        });
        true
    }
    pub fn start_check(self: &Arc<Self>) -> bool { self.begin(|e| e.check()) }
    pub fn start_speed(self: &Arc<Self>, node: &'static speed::Node) -> bool { self.begin(move |e| e.speed_test(node)) }
    pub fn start_page(self: &Arc<Self>, url: url::Url, bare: bool) -> bool { self.begin(move |e| e.page_test(&url, bare)) }
    pub fn start_game(self: &Arc<Self>, g: &'static games::Game) -> bool { self.begin(move |e| e.game_test(g)) }
    pub fn start_dns(self: &Arc<Self>) -> bool { self.begin(|e| e.dns_test()) }
    pub fn start_v6(self: &Arc<Self>) -> bool {
        self.begin(|e| {
            struct Done<'a>(&'a AtomicBool);
            impl Drop for Done<'_> { fn drop(&mut self) { self.0.store(false, SeqCst); } }
            e.lab.v6_busy.store(true, SeqCst);
            let _done = Done(&e.lab.v6_busy);
            e.v6_check();
        })
    }
    fn dns_test(&self) {
        let show = |step: &str| *lock(&self.lab.dns) = json!({ "running": true, "step": step });
        let v = dnsbest::run(&os::system_resolvers(), show);
        self.finish(&self.lab.dns, "dnsBest", v);
    }
    fn v6_view(&self) -> Value {
        let s: Option<ipv6::State> = self.db.get(&self.db.key("ipv6")).map(|x| x.0);
        let ok = s.as_ref().map(|s| (s.log.iter().filter(|x| x.1).count(), s.log.len()));
        json!({ "running": self.lab.v6_busy.load(SeqCst), "last": s.map(|s| json!({ "at": s.at, "kind": s.kind, "rows": s.rows, "result": ipv6::judge(&s), "ok": ok })) })
    }
    fn v6_check(&self) {
        let _one = lock(&self.lab.v6);
        let (net, key) = (self.db.net(), self.db.key("ipv6"));
        let new = ipv6::measure(now(), &os::system_resolvers());
        if self.db.net() != net { return; } // 量測中途換了網路
        let old: ipv6::State = self.db.get(&key).map(|x| x.0).unwrap_or_default();
        let (s, change) = ipv6::step(&old, new);
        let f = ipv6::judge(&s);
        self.db.set(&key, &s);
        match change {
            Some(ipv6::Change::Down) => self.emit("ipv6", "warning", "IPv6 連線故障", &format!("IPv4 正常。{}", f.detail)),
            Some(ipv6::Change::Up) => self.emit("ipv6", "good", "IPv6 連線恢復", &f.detail),
            None => {}
        }
    }
    /// 平常 5 分鐘一次；連不上時每分鐘再確認
    pub(super) fn v6_round(&self) {
        if self.quiet() { return; }
        let last = self.db.get::<ipv6::State>(&self.db.key("ipv6")).map(|x| x.0);
        if last.is_none_or(|s| now() - s.at >= if s.fails > 0 { 55_000 } else { 295_000 }) { self.v6_check(); }
    }
    /// 結果寫入記憶體與資料庫，補上時間與網路名稱
    fn finish(&self, slot: &Mutex<Value>, key: &str, mut v: Value) {
        (v["at"], v["net"]) = (json!(now()), json!(self.net_name()));
        self.db.set(key, &v);
        *lock(slot) = v;
    }
    fn page_test(&self, url: &url::Url, bare: bool) {
        let show = |step: &str| *lock(&self.lab.page) = json!({ "running": true, "url": webpage::shown(url), "step": step });
        let offline = || arr(&lock(&self.m).state["regions"]).iter().any(|r| r["domestic"] == true && r["state"] == "down");
        let v = webpage::run(url, bare, offline, show);
        self.finish(&self.lab.page, "page", v);
    }
    fn game_test(&self, g: &games::Game) {
        *lock(&self.lab.game) = json!({ "running": true, "game": g.id });
        let mut relays = Value::Null;
        if g.id == "steam" {
            let old = self.db.get::<Value>("relays");
            relays = match old { Some((v, at)) if now() - at < DAY => v, old => match games::fetch_relays() {
                Ok(v) => { self.db.set("relays", &v); v }
                Err(e) => { log!("Steam 中繼站清單更新失敗：{e}"); let Some((v, _)) = old else { return self.finish(&self.lab.game, "game", json!({ "game": g.id, "error": format!("無法取得 Steam 中繼站清單：{e}") })) }; v }
            } };
        }
        self.finish(&self.lab.game, "game", games::run(g, &relays));
    }
    fn net_name(&self) -> Option<String> {
        #[cfg(target_os = "android")] { os::net().map(|n| n.name) }
        #[cfg(not(target_os = "android"))] { None }
    }

    fn check(&self) {
        let t0 = now();
        let mut lines: Vec<Line> = vec![];
        let show = |lines: &[Line], step: &str| *lock(&self.lab.check) = json!({ "running": true, "at": t0, "step": step, "lines": lines });
        let cellular = os::MOBILE && os::metered();
        show(&lines, if cellular { "檢查電信商" } else { "檢查路由器" });
        // 當場量 1 秒，不受先前的下載或測速影響
        let count = || os::read_counters().map(|c| (c.name, c.rx + c.tx));
        let was = count();
        std::thread::sleep(secs(1));
        let traffic = was.zip(count()).filter(|(a, b)| a.0 == b.0).map_or(0.0, |(a, b)| b.1.saturating_sub(a.1) as f64 * 8.0);
        let gw = if cellular { None } else { os::default_gateway().map(|ip| (ip, checkup::ping(ip, 10))) };
        let home: Vec<_> = self.cfg.regions.iter().filter(|r| r.domestic).flat_map(|r| &r.targets).collect();
        let near: Vec<std::net::Ipv4Addr> = home.first().and_then(|t| self.target_ip(t)).map_or(vec![], |ip| routes::trace(&ip, 6, 2).hops).into_iter().filter(|(n, h)| { let cg = h.parse::<std::net::Ipv4Addr>().is_ok_and(|i| i.octets()[0] == 100); (*n > 1 || cellular) && (routes::is_public(h) || cg) }).filter_map(|(_, h)| h.parse().ok()).take(3).collect();
        // 由近到遠取第一個願意回應的節點
        let isp = near.into_iter().find(|ip| os::echo(*ip, 128, 1000).is_some_and(|e| e.end)).map(|ip| (ip, checkup::ping(ip, 6)));

        // 各端點同時量，同一端點之間留間隔
        let region = |r: &crate::config::Region| {
            let v = par(&r.targets, |t| {
                let s = self.target_ip(t).map_or(Sample { sent: 6, lost: 6, ms: None }, |ip| checkup::tcp(&ip, t.port.unwrap_or(443), 6));
                let b = lock(&self.m).base.get(&t.id).cloned().unwrap_or_default();
                (checkup::grade(&s, b.ready(), b.loss), s, b.ready())
            });
            let state = an::evaluate_region(&v.iter().map(|x| x.0).collect::<Vec<_>>());
            // 以回應最快的端點代表該區
            let best = v.iter().filter(|x| x.1.ms.is_some()).min_by(|a, b| a.1.ms.unwrap_or(0.0).total_cmp(&b.1.ms.unwrap_or(0.0)));
            let all = v.iter().fold(Sample::default(), |a, x| Sample { sent: a.sent + x.1.sent, lost: a.lost + x.1.lost, ms: None });
            let s = Sample { ms: best.and_then(|x| x.1.ms), ..all };
            (state, s, best.and_then(|x| x.2))
        };
        let usual = |b: Option<f64>| b.map_or("尚無平時值".into(), |b| format!("平時 {} ms", if b < 10.0 { format!("{b:.1}") } else { b.round().to_string() }));
        show(&lines, "檢查台灣境內");
        let tw: Vec<_> = self.cfg.regions.iter().filter(|r| r.domestic).map(|r| (r, region(r))).collect();
        let home_loss = tw.iter().any(|(_, (_, s, _))| s.lost > 0);
        if let Some((ip, s)) = &gw {
            let state = checkup::gateway_state(s, home_loss);
            lines.push(Line { key: "gateway", name: "路由器".into(), state, value: text(s), note: if s.dead() { "不回應 ping，無法判斷這一段".into() } else if state == "ok" && s.lost > 0 { "只是略過部分 ping，境內連線沒有丟包".into() } else { ip.to_string() } });
        }
        lines.push(match &isp {
            Some((ip, s)) if !s.dead() => Line { key: "isp", name: "電信商最近的節點".into(), state: "ok", value: text(&Sample { lost: 0, ..s.clone() }), note: ip.to_string() },
            _ => Line { key: "isp", name: "電信商最近的節點".into(), state: "learning", value: "不回應".into(), note: "節點常會略過 ping，不代表故障".into() },
        });
        for (r, (state, s, b)) in &tw { lines.push(Line { key: "home", name: r.name.clone(), state, value: text(s), note: usual(*b) }); }

        show(&lines, "檢查 DNS");
        let list: Vec<Resolver> = self.resolvers().iter().filter(|r| r.system).cloned().collect();
        let dns: Vec<_> = par(&list, |r| {
            let ip = r.ip.clone().unwrap_or_default();
            let rows: Vec<_> = (0..3).map(|_| probes::probe_resolver(&ip, &self.cfg.dns.domains)).collect();
            let e = an::evaluate_dns(&rows, &lock(&self.m).dns_base.get(&r.id).cloned().unwrap_or_default());
            (r.name.clone(), bare(&ip).to_string(), e)
        });
        for (n, ip, e) in &dns { lines.push(Line { key: "dns", name: if n.contains("DNS") { n.clone() } else { format!("{n} DNS") }, state: if e.state == "learning" { "ok" } else { e.state }, value: e.ms.map_or("沒有回應".into(), |m| format!("{} ms", m.round())), note: e.reason.clone().unwrap_or_else(|| ip.clone()) }); }

        show(&lines, "檢查海外");
        let abroad: Vec<_> = { let l: Vec<_> = self.cfg.regions.iter().filter(|r| !r.domestic).collect(); par(&l, |r| (*r, region(r))) };
        for (r, (state, s, b)) in &abroad { lines.push(Line { key: "abroad", name: r.name.clone(), state, value: text(s), note: usual(*b) }); }

        let worst = |s: &'static str| if s == "partial" { "ok" } else { s };
        let bad: HashSet<&str> = abroad.iter().filter(|x| matches!(x.1.0, "down" | "degraded")).map(|x| x.0.id.as_str()).collect();
        let mut faults: Vec<String> = vec![];
        for f in Self::data(&lock(&self.m), "faults").iter().flat_map(|d| arr(&d["faults"])).filter(|f| f["domestic"] != true && arr(&f["regions"]).iter().any(|x| x.as_str().is_some_and(|x| bad.contains(x)))) {
            let n = f["code"].as_str().unwrap_or(st(f, "name")).to_string();
            if !faults.contains(&n) { faults.push(n); }
        }
        let r = checkup::judge(&Facts {
            mobile: cellular, gateway: gw.map(|g| g.1), isp: isp.map(|i| i.1), home: tw.first().map_or("ok", |x| worst(x.1.0)), home_loss,
            abroad: abroad.iter().map(|(r, x)| (r.name.clone(), worst(x.0))).collect(), dns: dns.iter().map(|(n, ip, e)| (format!("{n}（{ip}）"), e.state, e.reason.clone())).collect(), traffic, faults,
            single: abroad.iter().filter(|x| x.1.0 == "partial").map(|x| x.0.name.clone()).collect(),
        });
        let word = |s: &str| match s { "ok" => "正常", "partial" => "單一端點異常", "degraded" => "品質下降", "down" => "沒有回應", _ => "無法判斷" };
        let time = chrono::Local::now().format("%Y-%m-%d %H:%M");
        let report = format!("NetWatch 網路體檢　{time}{}\n結論：{}\n{}\n\n{}\n\nNetWatch v{}；延遲為中位數。", self.net_name().map_or(String::new(), |n| format!("　{n}")), r.title, r.detail,
            lines.iter().map(|l| format!("{}：{}，{}（{}）", l.name, word(l.state), l.value, l.note)).collect::<Vec<_>>().join("\n"), env!("CARGO_PKG_VERSION"));
        let v = json!({ "at": now(), "lines": lines, "result": r, "report": report, "net": self.net_name() });
        self.db.set("check", &v);
        *lock(&self.lab.check) = v;
    }

    fn speed_test(&self, node: &speed::Node) {
        let start = now();
        let base = Mutex::new(json!({ "running": true, "at": start, "phase": "idle", "net": self.net_name(), "node": node.id, "noUp": !node.uploads(), "place": if node.id == "auto" { Value::Null } else { json!(format!("{}（{}）", node.name, node.org)) } }));
        let put = |k: &[(&str, Value)]| { let mut b = lock(&base); for (k, v) in k { b[*k] = v.clone(); } *lock(&self.lab.speed) = b.clone(); };
        put(&[]);
        self.lab.quiet.store(true, SeqCst);
        let r = (|| -> Result<(), String> {
            let ip = probes::resolve_host(node.host).ok_or("查不到測速點的位址")?;
            if node.id == "auto" {
                let site = speed::colo(&ip)?;
                put(&[("place", json!(site.as_deref().and_then(routes::place_of).and_then(|p| p.name()).or(site.map(|s| s.to_uppercase())).map(|p| format!("{p}（{}）", node.org))))]);
            }
            let idle = checkup::tcp(&ip, 443, 10);
            if idle.dead() { return Err("這個測速點目前連不上，請換一個".into()); }
            put(&[("idle", json!(idle.ms)), ("phase", json!("down"))]);
            // 使用行動數據時少用一些
            let (d, u) = if os::metered() { (40_000_000, 20_000_000) } else if node.id == "auto" { (400_000_000, 200_000_000) } else { (250_000_000, 100_000_000) };
            let used = std::cell::Cell::new(0u64);
            for (way, key, cap) in [(speed::Way::Down, "down", d), (speed::Way::Up, "up", u)] {
                if way == speed::Way::Up && !node.uploads() { continue; }
                put(&[("phase", json!(key)), ("now", json!(0))]);
                let o = speed::run(node, &ip, way, &speed::Limit { secs: 8.0, bytes: cap }, &self.lab.cancel, |bps, n| put(&[("now", json!(bps)), ("bytes", json!(used.get() + n))]))?;
                used.set(used.get() + o.bytes);
                put(&[(key, json!(o.bps)), (if key == "down" { "downMs" } else { "upMs" }, json!(o.ms)), ("bytes", json!(used.get()))]);
            }
            Ok(())
        })();
        let mut v = lock(&base).clone();
        if let Some(o) = v.as_object_mut() { for k in ["running", "phase", "now"] { o.remove(k); } }
        v["at"] = json!(now());
        match r {
            Ok(()) => {
                let mut l: Vec<Value> = self.db.get("speeds").map(|x| x.0).unwrap_or_default();
                l.insert(0, v.clone());
                l.truncate(30);
                self.db.set("speeds", &l);
                log!("測速 {}：下載 {}，上傳 {}", node.id, mbps(v["down"].as_f64().unwrap_or(0.0)), v["up"].as_f64().map_or("未提供".into(), mbps));
            }
            Err(e) => v["error"] = json!(e),
        }
        self.db.set("speed", &v);
        *lock(&self.lab.speed) = v;
    }
}

#[cfg(test)]
mod tests {
    use super::parse_target;
    #[test]
    fn targets() {
        let ok = |s: &str| parse_target(s).unwrap();
        assert_eq!(ok("8.8.8.8"), ("8.8.8.8".into(), None));
        assert_eq!(ok(" 192.168.1.10:8080 "), ("192.168.1.10".into(), Some(8080)));
        assert_eq!(ok("mc.example.com:25565"), ("mc.example.com".into(), Some(25565)));
        assert_eq!(ok("https://example.com/a?b"), ("example.com".into(), Some(443)));
        assert_eq!(ok("http://example.com:81/x"), ("example.com".into(), Some(81)));
        for bad in ["", "a", "8.8.8.8:0", "8.8.8.8:99999", "8.8.8.8:x", "127.0.0.1:80", "::1", "[2001:db8::1]:80", "300.1.1.1"] { assert!(parse_target(bad).is_err(), "{bad}"); }
    }
}
