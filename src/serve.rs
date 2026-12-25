//! 電腦版的本機網頁服務
use crate::engine::Engine;
use crate::http::{err, handle, Reply};
use crate::log;
use std::sync::Arc;
use tiny_http::{Header, Method, Request, Response, Server};

fn loopback(h: &str) -> bool { crate::re!(r"^(127\.0\.0\.1|localhost|\[::1\])(:\d+)?$").is_match(h) }
fn route(e: &Arc<Engine>, r: &Request, guard: bool) -> Reply {
    let h = |n: &str| r.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(n)).map_or("", |h| h.value.as_str());
    // 防 DNS rebinding 與跨站請求
    if guard && !loopback(h("host")) { return err(403, "host"); }
    let post = *r.method() == Method::Post;
    if post && h("origin") != format!("http://{}", h("host")) { return err(403, "origin"); }
    if !post && *r.method() != Method::Get { return err(405, "method"); }
    // 開放區網查看時，設定仍只能在這台電腦上修改
    if post && r.url().starts_with("/api/settings") && !r.remote_addr().is_some_and(|a| a.ip().is_loopback()) { return err(403, "只能在執行 NetWatch 的電腦上修改設定"); }
    if r.url().starts_with("/api/programs") && !r.remote_addr().is_some_and(|a| a.ip().is_loopback()) { return err(403, "只能在執行 NetWatch 的電腦上查看程式連線"); }
    handle(e, post, r.url())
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
            let x = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| route(&e, &r, guard))).unwrap_or_else(|_| err(500, "internal"));
            let mut o = Response::from_data(x.body).with_status_code(x.code);
            for (k, v) in [("content-type", x.mime), ("cache-control", x.cache), ("x-content-type-options", "nosniff"), ("content-security-policy", "default-src 'self'; style-src 'self' 'unsafe-inline'")] { o.add_header(Header::from_bytes(k, v).expect("固定標頭")); }
            let _ = r.respond(o);
        });
    });
    Ok(port)
}
