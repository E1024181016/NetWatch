//! 只供本機使用的網頁介面
use crate::engine::Engine;
use crate::{blocking, log};
use include_dir::{include_dir, Dir};
use serde_json::{json, Value};
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use tiny_http::{Header, Method, Request, Response, Server};

static PUBLIC: Dir = include_dir!("$CARGO_MANIFEST_DIR/public");
/// 沒有圖示檔時畫面改用文字標示
pub fn has_icon(id: &str) -> bool { PUBLIC.get_file(format!("icons/{id}.png")).is_some() }

type Out = Response<Cursor<Vec<u8>>>;
fn header(k: &str, v: &str) -> Header { Header::from_bytes(k, v).expect("固定標頭") }
fn json_out(code: u16, v: &Value) -> Out {
    Response::from_data(v.to_string()).with_status_code(code).with_header(header("content-type", "application/json; charset=utf-8")).with_header(header("cache-control", "no-store")).with_header(header("x-content-type-options", "nosniff"))
}
fn err(code: u16, e: &str) -> Out { json_out(code, &json!({ "error": e })) }
fn loopback(h: &str) -> bool { crate::re!(r"^(127\.0\.0\.1|localhost|\[::1\])(:\d+)?$").is_match(h) }

static CHECKING: AtomicI32 = AtomicI32::new(0);
static TRACING: AtomicBool = AtomicBool::new(false);
struct Done<F: Fn()>(F);
impl<F: Fn()> Drop for Done<F> { fn drop(&mut self) { (self.0)() } }

fn route(e: &Engine, r: &Request, guard: bool) -> Out {
    let h = |n: &str| r.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(n)).map_or("", |h| h.value.as_str());
    // 防 DNS rebinding 與跨站請求
    if guard && !loopback(h("host")) { return err(403, "host"); }
    let post = *r.method() == Method::Post;
    if post && h("origin") != format!("http://{}", h("host")) { return err(403, "origin"); }
    if !post && *r.method() != Method::Get { return err(405, "method"); }
    let Ok(u) = url::Url::parse("http://x").and_then(|b| b.join(r.url())) else { return err(400, "url") };
    let q = |k: &str| u.query_pairs().find(|x| x.0 == k).map(|x| x.1.into_owned());
    match (post, u.path()) {
        (false, "/api/state") => json_out(200, &e.state()),
        (false, "/api/history") => json_out(200, &e.history(q("hours").and_then(|h| h.parse().ok()).unwrap_or(6))),
        (false, "/api/map") => json_out(200, &e.map()),
        (true, "/api/dnscheck") => {
            let Some(d) = blocking::clean_domain(&q("domain").unwrap_or_default()) else { return err(400, "請輸入正確的網域，例如 example.com") };
            let n = CHECKING.fetch_add(1, Ordering::SeqCst);
            let _d = Done(|| { CHECKING.fetch_sub(1, Ordering::SeqCst); });
            if n >= 3 { return err(429, "查詢太頻繁，請稍候"); }
            json_out(200, &e.check_domain(&d))
        }
        (true, "/api/svcpath") => e.service_path(&q("id").unwrap_or_default(), q("fresh").is_some()).map_or_else(|| err(404, "找不到目的地"), |v| json_out(200, &v)),
        (true, "/api/trace") => {
            if TRACING.swap(true, Ordering::SeqCst) { return err(429, "已有路由追蹤進行中，請稍候"); }
            let _d = Done(|| TRACING.store(false, Ordering::SeqCst));
            e.traceroute(&q("id").unwrap_or_default()).map_or_else(|| err(404, "找不到端點"), |v| json_out(200, &v))
        }
        (false, p) => {
            let p = if p == "/" { "index.html" } else { &p[1..] };
            let Some(f) = PUBLIC.get_file(p) else { return err(404, "not found") };
            let mime = match p.rsplit('.').next() { Some("html") => "text/html", Some("js") => "text/javascript", Some("css") => "text/css", Some("json") => "application/json", Some("svg") => "image/svg+xml", Some("png") => "image/png", _ => "application/octet-stream" };
            Response::from_data(f.contents()).with_header(header("content-type", &if mime == "image/png" { mime.to_string() } else { format!("{mime}; charset=utf-8") }))
                .with_header(header("cache-control", if p.starts_with("icons/") { "max-age=86400" } else { "no-cache" })).with_header(header("x-content-type-options", "nosniff"))
                .with_header(header("content-security-policy", "default-src 'self'; style-src 'self' 'unsafe-inline'"))
        }
        _ => err(404, "not found"),
    }
}
/// 回傳實際使用的連接埠。設定的連接埠被占用時，fallback 允許改用系統指定的
pub fn serve(e: Arc<Engine>, fallback: bool) -> Result<u16, String> {
    let (host, port) = (e.cfg.host.clone(), e.cfg.port);
    let s = match Server::http((host.as_str(), port)) {
        Ok(s) => s,
        Err(x) if fallback => { log!("連接埠 {port} 無法使用（{x}），改用其他連接埠"); Server::http((host.as_str(), 0)).map_err(|x| x.to_string())? }
        Err(x) => return Err(format!("連接埠 {port} 無法使用：{x}")),
    };
    let port = s.server_addr().to_ip().map_or(port, |a| a.port());
    let guard = ["127.0.0.1", "localhost", "::1"].contains(&host.as_str());
    std::thread::spawn(move || for r in s.incoming_requests() {
        let e = e.clone();
        std::thread::spawn(move || {
            let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| route(&e, &r, guard))).unwrap_or_else(|_| err(500, "internal"));
            let _ = r.respond(out);
        });
    });
    Ok(port)
}
