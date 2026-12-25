//! 程式連線：附上對方的業者與地點
use super::*;
use crate::conns;
use std::sync::atomic::Ordering;

#[derive(Default)]
pub(super) struct Peers { known: Mutex<HashMap<String, Option<HopInfo>>>, busy: std::sync::atomic::AtomicBool, udp: crate::udp::Udp }

impl Engine {
    /// 開啟時會跳出 Windows 的權限確認
    pub fn watch_udp(&self, on: bool) { if on { self.peers.udp.start() } else { self.peers.udp.stop() } }
    /// 業者查詢在背景進行，先回傳已知的部分。查過的位址只留在記憶體，不寫入資料庫
    pub fn programs(self: &Arc<Self>) -> Value {
        let (udp, flows, talks) = self.peers.udp.view();
        let list = conns::group(&conns::list(), &flows, &talks, &conns::names());
        let mut todo: Vec<String> = vec![];
        let (known, hops) = (lock(&self.peers.known), lock(&self.m).hops.clone());
        let programs: Vec<Value> = list.iter().map(|p| json!({ "name": p.name, "pids": p.pids, "items": p.peers.iter().map(|x| {
            let (ip, net) = (x.ip.to_string(), conns::public(&x.ip));
            // 業者查詢與路徑追蹤只支援 IPv4
            let v4 = x.ip.is_ipv4();
            let info = hops.get(&ip).or_else(|| known.get(&ip).and_then(|k| k.as_ref()));
            let wait = net && v4 && info.is_none() && !known.contains_key(&ip);
            if wait && !todo.contains(&ip) { todo.push(ip.clone()); }
            let org = info.and_then(|i| routes::org_of(i.asn, i.org.as_deref(), i.host.as_deref()));
            let c = if net { self.cloud(&ip, info.and_then(|i| i.asn)) } else { Default::default() };
            let place = info.and_then(|i| routes::locate(i.host.as_deref(), i.asn)).or(c.place).and_then(|p| p.city.or_else(|| p.cc.as_deref().and_then(routes::country).map(Into::into)));
            json!({ "ip": ip, "port": x.port, "n": x.n, "open": x.open, "udp": x.udp.map(|l| l.rate), "entry": c.entry, "reply": x.reply.filter(|_| c.entry), "lan": !net, "trace": v4, "wait": wait, "icon": org.as_deref().and_then(|o| logo(get(T::ORG_ICON, o))), "org": org, "host": info.and_then(|i| i.host.as_ref()), "place": place })
        }).collect::<Vec<_>>() })).collect();
        drop(known);
        if !todo.is_empty() && !self.peers.busy.swap(true, Ordering::SeqCst) {
            let e = self.clone();
            std::thread::spawn(move || {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| for b in todo.chunks(8).take(12) {
                    let got = par(b, |ip| routes::lookup_hop(ip));
                    let mut k = lock(&e.peers.known);
                    if k.len() > 3000 { k.clear(); }
                    k.extend(b.iter().cloned().zip(got));
                }));
                e.peers.busy.store(false, Ordering::SeqCst);
            });
        }
        json!({ "at": now(), "programs": programs, "udp": udp })
    }
}
