use crate::util::{median, par, random_hex, random_u16, secs};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

const RETRANSMIT_MS: f64 = 1000.0; // 首次 SYN 重送為 1 秒，超過代表第一個封包遺失

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Probe { pub rtt: Option<f64>, pub sent: i64, pub lost: i64 }

pub fn millis(t: Instant) -> f64 { t.elapsed().as_secs_f64() * 1000.0 }

pub fn tcp_connect(ip: &str, port: u16) -> Option<f64> {
    let a = SocketAddr::new(ip.parse().ok()?, port);
    let t = Instant::now();
    TcpStream::connect_timeout(&a, Duration::from_millis(2500)).ok()?;
    Some(millis(t))
}
/// 每回合兩次 TCP 握手；rtt 取較小者，lost 計入逾時與 SYN 重送
pub fn probe_target(ip: &str, port: u16) -> Probe {
    let mut p = Probe { rtt: None, sent: 2, lost: 0 };
    for _ in 0..2 {
        match tcp_connect(ip, port) {
            None => p.lost += 1,
            Some(r) => { if r >= RETRANSMIT_MS { p.lost += 1; } p.rtt = Some(p.rtt.map_or(r, |x| x.min(r))); }
        }
    }
    p
}

// ---------- DNS ----------
pub const A: u16 = 1;
pub const NS: u16 = 2;
pub const PTR: u16 = 12;
pub const TXT: u16 = 16;
pub const AAAA: u16 = 28;
const RCODES: [&str; 6] = ["NOERROR", "FORMERR", "SERVFAIL", "NXDOMAIN", "NOTIMP", "REFUSED"];

pub fn encode_query(id: u16, name: &str, typ: u16, class: u16, recurse: bool) -> Vec<u8> {
    let mut b = Vec::with_capacity(name.len() + 18);
    b.extend(id.to_be_bytes());
    b.extend(if recurse { [1u8, 0] } else { [0, 0] });
    b.extend([0, 1, 0, 0, 0, 0, 0, 0]);
    for l in name.split('.').filter(|l| !l.is_empty()) { b.push(l.len().min(63) as u8); b.extend(&l.as_bytes()[..l.len().min(63)]); }
    b.push(0);
    b.extend(typ.to_be_bytes());
    b.extend(class.to_be_bytes());
    b
}
#[derive(Debug, Clone, Default)]
pub struct Answer { pub id: u16, pub rcode: u8, pub truncated: bool, pub a: Vec<Ipv4Addr>, pub aaaa: Vec<std::net::Ipv6Addr>, pub txt: Vec<String>, pub ptr: Vec<String> }

fn u16at(b: &[u8], o: usize) -> Option<u16> { Some(u16::from_be_bytes([*b.get(o)?, *b.get(o + 1)?])) }
fn skip_name(b: &[u8], mut o: usize) -> Option<usize> {
    loop {
        let l = *b.get(o)? as usize;
        if l == 0 { return Some(o + 1); }
        if l & 0xc0 == 0xc0 { return Some(o + 2); }
        o += l + 1;
    }
}
fn read_name(b: &[u8], mut o: usize) -> Option<String> {
    let mut parts = vec![];
    for _ in 0..128 { // 壓縮指標可能互相指向，限制次數
        let l = *b.get(o)? as usize;
        if l == 0 { return Some(parts.join(".")); }
        if l & 0xc0 == 0xc0 { o = (l & 0x3f) << 8 | *b.get(o + 1)? as usize; continue; }
        parts.push(String::from_utf8_lossy(b.get(o + 1..o + 1 + l)?).into_owned());
        o += l + 1;
    }
    None
}
/// 不是回應封包時回傳 None；內容不完整時保留已讀到的部分
pub fn decode(b: &[u8]) -> Option<Answer> {
    if b.len() < 12 || b[2] & 0x80 == 0 { return None; }
    let mut r = Answer { id: u16at(b, 0)?, rcode: b[3] & 15, truncated: b[2] & 2 != 0, ..Default::default() };
    let _ = (|| {
        let mut o = 12;
        for _ in 0..u16at(b, 4)? { o = skip_name(b, o)? + 4; }
        for _ in 0..u16at(b, 6)? {
            o = skip_name(b, o)?;
            let (typ, len) = (u16at(b, o)?, u16at(b, o + 8)? as usize);
            o += 10;
            let d = b.get(o..o + len)?;
            match typ {
                A if len == 4 => r.a.push(Ipv4Addr::new(d[0], d[1], d[2], d[3])),
                AAAA if len == 16 => r.aaaa.push(<[u8; 16]>::try_from(d).ok()?.into()),
                PTR => r.ptr.push(read_name(b, o)?),
                TXT => {
                    let (mut p, mut s) = (0, Vec::<u8>::new());
                    while p < len { let n = d[p] as usize; s.extend(&d[p + 1..(p + 1 + n).min(len)]); p += n + 1; }
                    r.txt.push(s.iter().map(|c: &u8| *c as char).collect());
                }
                _ => {}
            }
            o += len;
        }
        Some(())
    })();
    Some(r)
}

#[derive(Debug, Clone, Default)]
pub struct Reply { pub status: String, pub ms: Option<f64>, pub ans: Answer }
impl Reply {
    fn err(s: &str) -> Self { Reply { status: s.into(), ..Default::default() } }
    pub fn a(&self) -> Vec<String> { self.ans.a.iter().map(|x| x.to_string()).collect() }
}
fn server_addr(s: &str) -> Option<SocketAddr> {
    if s.contains(':') { format!("[{s}]:53").parse().ok() } else { Some(SocketAddr::new(s.parse::<IpAddr>().ok()?, 53)) }
}
pub fn dns_ask(server: &str, name: &str, typ: u16, class: u16, recurse: bool) -> Reply {
    let timeout = Duration::from_millis(2500);
    let Some(to) = server_addr(server) else { return Reply::err("NETERR") };
    let id = random_u16();
    let q = encode_query(id, name, typ, class, recurse);
    let t0 = Instant::now();
    let done = |ans: Answer, ms| Reply { status: RCODES.get(ans.rcode as usize).map_or_else(|| format!("RCODE{}", ans.rcode), |s| s.to_string()), ms: Some(ms), ans };
    // connect 讓核心只接受來自該伺服器的回應
    let Ok(s) = UdpSocket::bind(if to.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" }).and_then(|s| { s.connect(to)?; s.send(&q)?; Ok(s) }) else { return Reply::err("NETERR") };
    let mut b = [0u8; 4096];
    loop {
        let left = timeout.saturating_sub(t0.elapsed());
        if left.is_zero() { return Reply::err("TIMEOUT"); }
        let _ = s.set_read_timeout(Some(left));
        match s.recv(&mut b) {
            Ok(n) => {
                let ms = millis(t0);
                if let Some(r) = decode(&b[..n]).filter(|r| r.id == id) {
                    if r.truncated && let Some(full) = dns_tcp(to, &q, id) { return done(full, ms); }
                    return done(r, ms);
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => return Reply::err("TIMEOUT"),
            Err(_) => return Reply::err("NETERR"),
        }
    }
}
fn dns_tcp(to: SocketAddr, q: &[u8], id: u16) -> Option<Answer> {
    let mut s = TcpStream::connect_timeout(&to, secs(3)).ok()?;
    s.set_read_timeout(Some(secs(3))).ok()?;
    s.write_all(&[&(q.len() as u16).to_be_bytes()[..], q].concat()).ok()?;
    let mut l = [0u8; 2];
    s.read_exact(&mut l).ok()?;
    let mut b = vec![0u8; u16::from_be_bytes(l) as usize];
    s.read_exact(&mut b).ok()?;
    decode(&b).filter(|r| r.id == id)
}
pub fn dns_query(server: &str, name: &str) -> Reply { dns_ask(server, name, A, 1, true) }

/// 依序詢問系統 DNS 與公用 DNS，直到有明確答案；全部沒回應才回傳 None
pub fn lookup(name: &str, typ: u16) -> Option<Answer> {
    let mut servers = crate::os::system_resolvers();
    for s in ["168.95.1.1", "8.8.8.8"] { if !servers.iter().any(|x| x == s) { servers.push(s.into()); } }
    servers.iter().map(|s| dns_ask(s, name, typ, 1, true)).find(|r| r.status == "NOERROR" || r.status == "NXDOMAIN").map(|r| r.ans)
}
pub fn resolve_host(host: &str) -> Option<String> {
    let mut servers = crate::os::system_resolvers();
    servers.truncate(2);
    servers.extend(["168.95.1.1".into(), "8.8.8.8".into()]);
    servers.iter().find_map(|s| dns_query(s, host).ans.a.first().map(|x| x.to_string()))
}

pub fn is_bogon(ip: &str) -> bool {
    let Ok(ip) = ip.parse::<Ipv4Addr>() else { return false };
    let [a, b, ..] = ip.octets();
    a == 0 || a == 10 || a == 127 || a >= 224 || (a == 169 && b == 254) || (a == 172 && (16..32).contains(&b)) || (a == 192 && b == 168)
        || (a == 100 && (64..128).contains(&b)) || (a == 198 && (b == 18 || b == 19))
}

#[derive(Clone, Debug, Default)]
pub struct DnsRow { pub ok: i64, pub total: i64, pub ms: Option<f64>, pub fresh_ms: Option<f64>, pub hijack: bool, pub failed: Vec<String>, pub bogus: Vec<String> }

pub fn probe_resolver(ip: &str, domains: &[String]) -> DnsRow {
    // 隨機子網域不可能在快取中，用來量測真正往外遞迴的時間；有 A 紀錄代表 NXDOMAIN 遭改寫
    let mut names = vec![format!("nw-{}.example.com", random_hex(6))];
    names.extend(domains.iter().cloned());
    let mut rs = par(&names, |d| dns_query(ip, d));
    let fresh = rs.remove(0);
    let pick = |f: &dyn Fn(&Reply) -> bool| domains.iter().zip(&rs).filter(|(_, r)| f(r)).map(|(d, _)| d.clone()).collect::<Vec<_>>();
    let failed = pick(&|r| r.status != "NOERROR" || r.ans.a.is_empty());
    DnsRow {
        total: domains.len() as i64, ok: (domains.len() - failed.len()) as i64, ms: median(rs.iter().map(|r| r.ms)),
        fresh_ms: if ["NOERROR", "NXDOMAIN"].contains(&fresh.status.as_str()) { fresh.ms } else { None },
        hijack: !fresh.ans.a.is_empty(), bogus: pick(&|r| r.a().iter().any(|x| is_bogon(x))), failed,
    }
}
pub fn probe_authoritative(ip: &str, zone: &str) -> DnsRow {
    let r = dns_ask(ip, zone, NS, 1, false);
    let ok = r.status == "NOERROR";
    DnsRow { total: 1, ok: ok as i64, ms: r.ms, failed: if ok { vec![] } else { vec![zone.into()] }, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dns_packets() {
        let mut b = encode_query(7, "a.tw", A, 1, true);
        b.extend([0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 1, 2, 3, 4]);
        b[2] = 0x81; b[3] = 0x80; b[7] = 1;
        let r = decode(&b).unwrap();
        assert_eq!((r.id, r.rcode, r.truncated, r.a[0].to_string()), (7, 0, false, "1.2.3.4".into()));
        assert!(decode(&[0, 1]).is_none());
        for n in 12..b.len() { decode(&b[..n]); } // 任何截斷都不可當掉
        assert!(is_bogon("10.1.1.1") && is_bogon("198.18.0.5") && !is_bogon("8.8.8.8"));
    }
    #[test]
    fn ipv6_answer() {
        let mut b = encode_query(7, "a.tw", AAAA, 1, true);
        b.extend([0xc0, 12, 0, 28, 0, 1, 0, 0, 0, 60, 0, 16, 0x20, 1, 0xb0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        b[2] = 0x81; b[7] = 1;
        assert_eq!(decode(&b).unwrap().aaaa[0].to_string(), "2001:b000::1");
        for n in 12..b.len() { decode(&b[..n]); }
    }
    #[test]
    fn txt_and_damaged() {
        let mut b = vec![0, 1, 0x84, 0, 0, 1, 0, 1, 0, 0, 0, 0, 1, 97, 0, 0, 16, 0, 3, 0xc0, 12, 0, 16, 0, 3, 0, 0, 0, 0, 0, 6, 5];
        b.extend(b"tpe03");
        assert_eq!(decode(&b).unwrap().txt, ["tpe03"]);
        assert!(decode(&b[..20]).unwrap().txt.is_empty());
        assert!(decode(&[0; 3]).is_none());
        // 壓縮指標指向自己
        assert!(read_name(&[0xc0, 0], 0).is_none());
    }
    #[test]
    fn scoped_server() { assert!(server_addr("fe80::1%12").is_some() && server_addr("1.1.1.1").is_some() && server_addr("x").is_none()); }
}
