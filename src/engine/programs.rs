//! 程式連線：附上對方的業者與地點
use super::*;
use crate::conns;
use std::sync::atomic::Ordering;

#[derive(Default)]
pub(super) struct Peers { known: Mutex<HashMap<String, Option<HopInfo>>>, /** 地點不明的位址的延遲，用來判斷是不是就在台灣 */ near: Mutex<HashMap<String, Option<u32>>>, busy: std::sync::atomic::AtomicBool, udp: crate::udp::Udp }

impl Engine {
    /// 開啟時會跳出 Windows 的權限確認
    pub fn watch_udp(&self, on: bool) { if on { self.peers.udp.start() } else { self.peers.udp.stop() } }
    /// 業者查詢在背景進行，先回傳已知的部分。查過的位址只留在記憶體，不寫入資料庫
    pub fn programs(self: &Arc<Self>) -> Value {
        let (udp, flows, talks) = self.peers.udp.view();
        let names = conns::names();
        let me = names.get(&std::process::id());
        let list = conns::group(&conns::list(), &flows, &talks, &names);
        let mut todo: Vec<String> = vec![];
        let (known, hops) = (lock(&self.peers.known), lock(&self.m).hops.clone());
        let near = lock(&self.peers.near).clone();
        let programs: Vec<Value> = list.iter().map(|p| json!({ "name": p.name, "own": Some(&p.name) == me, "pids": p.pids, "items": p.peers.iter().map(|x| {
            let (ip, net) = (x.ip.to_string(), conns::public(&x.ip));
            // 業者查詢與路徑追蹤只支援 IPv4
            let v4 = x.ip.is_ipv4();
            let info = hops.get(&ip).or_else(|| known.get(&ip).and_then(|k| k.as_ref()));
            let wait = net && v4 && info.is_none() && !known.contains_key(&ip);
            let org = info.and_then(|i| routes::org_of(i.asn, i.org.as_deref(), i.host.as_deref()));
            let c = if net { self.cloud(&ip, info.and_then(|i| i.asn)) } else { Default::default() };
            let site = info.and_then(|i| routes::locate(i.host.as_deref(), i.asn)).or(c.place).unwrap_or_default();
            let place = site.city.clone().or_else(|| site.cc.as_deref().and_then(routes::country).map(Into::into));
            if (wait || net && v4 && place.is_none() && !near.contains_key(&ip)) && !todo.contains(&ip) { todo.push(ip.clone()); }
            json!({ "ip": ip, "port": x.port, "n": x.n, "open": x.open, "udp": x.udp.map(|l| l.rate), "entry": c.entry, "reply": x.reply.filter(|_| c.entry), "lan": !net, "trace": v4, "wait": wait, "icon": org.as_deref().and_then(|o| logo(get(T::ORG_ICON, o))), "org": org, "host": info.and_then(|i| i.host.as_ref()), "place": place, "cc": site.cc, "at": site.at, "ms": near.get(&ip) })
        }).collect::<Vec<_>>() })).collect();
        drop(known);
        if !todo.is_empty() && !self.peers.busy.swap(true, Ordering::SeqCst) {
            let e = self.clone();
            std::thread::spawn(move || {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| for b in todo.chunks(8).take(12) {
                    let got = par(b, |ip| {
                        let i = { let k = lock(&e.peers.known).get(ip).cloned(); k.or_else(|| lock(&e.m).hops.get(ip).cloned().map(Some)) }.unwrap_or_else(|| routes::lookup_hop(ip));
                        if i.as_ref().and_then(|i| routes::locate(i.host.as_deref(), i.asn)).is_none() {
                            let ms = routes::ping_ms(ip);
                            let mut n = lock(&e.peers.near);
                            if n.len() > 3000 { n.clear(); }
                            n.insert(ip.clone(), ms);
                        }
                        i
                    });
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
