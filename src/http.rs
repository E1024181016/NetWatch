//! 畫面與資料的請求處理；電腦版另以本機連接埠提供
use crate::engine::Engine;
use crate::blocking;
use include_dir::{include_dir, Dir};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

static PUBLIC: Dir = include_dir!("$CARGO_MANIFEST_DIR/public");
/// 沒有圖示檔時畫面改用文字標示
pub fn has_icon(id: &str) -> bool { PUBLIC.get_file(format!("icons/{id}.png")).is_some() }

pub struct Reply { pub code: u16, pub mime: &'static str, pub cache: &'static str, pub body: Cow<'static, [u8]> }
const JSON: &str = "application/json; charset=utf-8";
fn json_out(code: u16, v: &Value) -> Reply { Reply { code, mime: JSON, cache: "no-store", body: v.to_string().into_bytes().into() } }
pub fn err(code: u16, e: &str) -> Reply { json_out(code, &json!({ "error": e })) }

const BUSY: &str = "目前無法開始：另一項檢測還在進行，或沒有網路";
static CHECKING: AtomicI32 = AtomicI32::new(0);
static TRACING: AtomicBool = AtomicBool::new(false);
static TESTING: AtomicBool = AtomicBool::new(false);
struct Done<F: Fn()>(F);
impl<F: Fn()> Drop for Done<F> { fn drop(&mut self) { (self.0)() } }

pub fn handle(e: &Arc<Engine>, post: bool, url: &str) -> Reply {
    let Ok(u) = url::Url::parse("http://x").and_then(|b| b.join(url)) else { return err(400, "url") };
    let q = |k: &str| u.query_pairs().find(|x| x.0 == k).map(|x| x.1.into_owned());
    match (post, u.path()) {
        (false, "/api/state") => json_out(200, &e.state()),
        (false, "/api/history") => json_out(200, &e.history(q("hours").and_then(|h| h.parse().ok()).unwrap_or(6))),
        (false, "/api/events") => json_out(200, &e.events(q("before").and_then(|b| b.parse().ok()).unwrap_or(i64::MAX))),
        (false, "/api/replay") => q("id").and_then(|i| e.replay(i.parse().ok()?)).map_or_else(|| err(404, "找不到這個事件"), |v| json_out(200, &v)),
        (false, "/api/routechange") => q("id").and_then(|i| e.route_change(&i, q("at")?.parse().ok()?)).map_or_else(|| err(404, "找不到這次路由改變的紀錄"), |v| json_out(200, &v)),
        #[cfg(not(target_os = "android"))]
        (false, "/api/programs") => json_out(200, &e.programs()),
        #[cfg(not(target_os = "android"))]
        (false, "/api/programs/watch") => json_out(200, &e.game_view()),
        #[cfg(not(target_os = "android"))]
        (true, "/api/programs/watch") => match q("do").as_deref() {
            Some("stop") => { e.game_stop(); json_out(200, &e.game_view()) }
            Some("clear") => { e.game_clear(); json_out(200, &e.game_view()) }
            _ => e.game_start(&q("ip").unwrap_or_default(), &q("name").unwrap_or_default()).map_or_else(|x| err(400, &x), |_| json_out(200, &e.game_view())),
        }
        #[cfg(not(target_os = "android"))]
        (true, "/api/programs/udp") => { e.watch_udp(q("on").as_deref() == Some("1")); json_out(200, &json!({ "ok": true })) }
        (false, "/api/settings") => json_out(200, &e.settings()),
        (true, "/api/settings") => e.change(&q("key").unwrap_or_default(), &q("value").unwrap_or_default()).map_or_else(|x| err(400, x), |v| json_out(200, &v)),
        (true, "/api/settings/voice") => e.try_voice().map_or_else(|x| err(502, &x), |_| json_out(200, &json!({ "ok": true }))),
        (true, "/api/settings/test") => {
            if TESTING.swap(true, Ordering::SeqCst) { return err(429, "測試通知傳送中，請稍候"); }
            let _d = Done(|| TESTING.store(false, Ordering::SeqCst));
            json_out(200, &match e.test_note() { None => json!({ "webhook": null }), Some(Ok(())) => json!({ "webhook": true }), Some(Err(x)) => json!({ "webhook": false, "error": x }) })
        }
        (false, "/api/aurora") => json_out(200, &e.aurora(q("auto").is_some())),
        (false, "/api/storm") => match q("id").and_then(|x| x.parse().ok()) { Some(id) => match e.storm(id) { Ok(v) => json_out(200, &v), Err(x) => err(502, &x) }, None => err(400, "缺少編號") },
        (false, "/api/sats") => json_out(200, &e.sats(q("auto").is_some())),
        (false, "/api/map") => json_out(200, &e.map()),
        (true, "/api/dnscheck") => {
            let Some(d) = blocking::clean_domain(&q("domain").unwrap_or_default()) else { return err(400, "請輸入正確的網域，例如 example.com") };
            let n = CHECKING.fetch_add(1, Ordering::SeqCst);
            let _d = Done(|| { CHECKING.fetch_sub(1, Ordering::SeqCst); });
            if n >= 3 { return err(429, "查詢太頻繁，請稍候"); }
            json_out(200, &e.check_domain(&d))
        }
        (true, "/api/svcpath") => e.service_path(&match q("target") { Some(t) => match crate::routes::clean_target(&t) { Ok(t) => format!("ip:{t}"), Err(x) => return err(400, x) }, None => q("id").filter(|i| !i.starts_with("ip:")).unwrap_or_default() }, q("fresh").is_some()).map_or_else(|| err(404, "找不到目的地"), |v| json_out(200, &v)),
        (true, "/api/mine") => e.add_mine(&q("target").unwrap_or_default(), &q("name").unwrap_or_default()).map_or_else(|x| err(400, &x), |v| json_out(200, &v)),
        (true, "/api/mine/remove") => if e.remove_mine(&q("id").unwrap_or_default()) { json_out(200, &json!({})) } else { err(404, "找不到這個目標") },
        (false, "/api/stats") => json_out(200, &e.stats(q("days").and_then(|d| d.parse().ok()).unwrap_or(7))),
        (false, "/api/lab") => json_out(200, &e.lab_view()),
        (false, "/api/country") => e.country(&q("id").unwrap_or_default()).map_or_else(|x| err(502, &x), |v| json_out(200, &v)),
        (true, p @ ("/api/checkup" | "/api/speed")) => if match (p, crate::speed::node(&q("node").unwrap_or("auto".into()))) { ("/api/checkup", _) => e.start_check(), (_, Some(n)) => e.start_speed(n), _ => return err(400, "沒有這個測速點") } { json_out(200, &e.lab_view()) } else { err(409, BUSY) },
        (true, "/api/webpage") => match crate::webpage::parse(&q("url").unwrap_or_default()) { Err(x) => err(400, x), Ok((u, bare)) => if e.start_page(u, bare) { json_out(200, &e.lab_view()) } else { err(409, BUSY) } },
        (true, "/api/dnsbest") => if e.start_dns() { json_out(200, &e.lab_view()) } else { err(409, BUSY) },
        (true, "/api/ipv6") => if e.start_v6() { json_out(200, &e.lab_view()) } else { err(409, BUSY) },
        (true, "/api/game") => match crate::games::game(&q("id").unwrap_or_default()) { None => err(400, "沒有這個遊戲"), Some(g) => if e.start_game(g) { json_out(200, &e.lab_view()) } else { err(409, BUSY) } },
        (true, "/api/update") => if e.ask_update() { json_out(200, &json!({})) } else { err(409, "目前沒有可以自動安裝的新版本") },
        (true, "/api/mini") => if e.ask_mini(q("on").as_deref() == Some("1")) { json_out(200, &json!({})) } else { err(404, "只有電腦版的視窗程式有小視窗") },
        (true, "/api/full") => if e.ask_full(q("on").as_deref() == Some("1")) { json_out(200, &json!({})) } else { err(404, "只有電腦版的視窗程式可以切換") },
        (true, "/api/wall") => if e.ask_wall(q("on").as_deref() == Some("1")) { json_out(200, &json!({})) } else { err(404, "只有電腦版的視窗程式可以當桌布") },
        (true, "/api/lab/stop") => { e.stop_lab(); json_out(200, &json!({})) }
        (true, "/api/trace") => {
            if TRACING.swap(true, Ordering::SeqCst) { return err(429, "已有路由追蹤進行中，請稍候"); }
            let _d = Done(|| TRACING.store(false, Ordering::SeqCst));
            e.traceroute(&q("id").unwrap_or_default()).map_or_else(|| err(404, "找不到端點"), |v| json_out(200, &v))
        }
        (false, p) => {
            let p = if p == "/" { "index.html" } else { &p[1..] };
            let Some(f) = PUBLIC.get_file(p) else { return err(404, "not found") };
            let mime = match p.rsplit('.').next() { Some("html") => "text/html; charset=utf-8", Some("js") => "text/javascript; charset=utf-8", Some("css") => "text/css; charset=utf-8", Some("json") => JSON, Some("svg") => "image/svg+xml", Some("png") => "image/png", _ => "application/octet-stream" };
            Reply { code: 200, mime, cache: if p.starts_with("icons/") { "max-age=86400" } else { "no-cache" }, body: f.contents().into() }
        }
        _ => err(404, "not found"),
    }
}
