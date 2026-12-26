//! 在畫面上調整的設定與通知規則；存在資料庫，立即生效，優先於設定檔
use crate::config::Config;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// 通知類別；代號會存進資料庫，不可更改
pub const KINDS: [(&str, &str, &str); 9] = [
    ("net", "連線狀態", "斷線、海外或 DNS 異常"), ("cable", "海纜障礙", "新增、修復與預計修復日期變更"), ("route", "路由改變", "到海外的路徑改走其他電信商或國家"),
    ("dns", "DNS 機房改變", "公共 DNS 改由其他國家的機房服務"), ("block", "DNS 封鎖", "許多網站共用的平台被封鎖"), ("svc", "服務障礙", "社群、影音、遊戲等服務"),
    ("mine", "我的目標", "自己加入的目標連不上"), ("ipv6", "IPv6", "IPv6 故障與恢復"), ("update", "新版本", "NetWatch 有新版本"),
];
const PROBE: [u64; 3] = [30, 60, 120];
const SERVICE: [u64; 4] = [60, 120, 300, 600];
const ROUTE: [u64; 4] = [0, 15, 30, 60];

/// 語音播報；唸哪些事件沿用通知類別與勿擾時段
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Voice {
    pub on: bool, pub volume: u32, /* 語速，-10 到 10 */ pub rate: i32, /* 語音代號，空的用系統的第一個 */ pub who: String,
    /// 連同說明一起唸
    pub full: bool,
}
impl Default for Voice { fn default() -> Self { Voice { on: false, volume: 80, rate: 0, who: String::new(), full: false } } }
const RATE: [i32; 3] = [-3, 0, 3];
/// 整理成適合唸出來的句子：去掉括號、換成口語的單位
pub fn spoken(title: &str, detail: &str, full: bool) -> String {
    let clean = |s: &str| {
        let (mut o, mut deep) = (String::new(), 0);
        for c in s.chars() { match c { '（' | '(' => deep += 1, '）' | ')' if deep > 0 => deep -= 1, _ if deep > 0 => {} '：' | '\n' | '；' => o.push('，'), '→' => o.push_str('到'.encode_utf8(&mut [0; 4])), '「' | '」' => {} c => o.push(c) } }
        o.replace(" ms", " 毫秒").replace("DNS", "D N S").replace("IPv", "I P v").replace("NetWatch", "Net Watch")
    };
    let mut t = clean(title);
    if full && !detail.is_empty() { t = format!("{}。{}", t.trim_end_matches('。'), clean(detail)); }
    // 太長時停在最後一個完整的句子
    if t.chars().count() > 200 { let cut: String = t.chars().take(200).collect(); t = cut.rfind('。').map_or(cut.clone(), |i| cut[..i].into()); }
    t
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub probe: Option<u64>, pub service: Option<u64>, pub route: Option<u64>, pub update: Option<bool>,
    /// 沒設定過時採用設定檔；空字串代表停用
    pub webhook: Option<String>,
    pub svc_off: Vec<String>, pub kind_off: Vec<String>, pub recover: bool,
    /// 勿擾時段，以當天 0 點起的分鐘數表示
    pub quiet: bool, pub from: u32, pub to: u32, pub urgent: bool,
    /// 用過的最長間隔（延遲、服務）；回顧較早的紀錄時才不會把間隔誤認為沒有量測
    pub slow: [u64; 2],
    pub voice: Voice,
}
impl Default for Settings {
    fn default() -> Self { Settings { probe: None, service: None, route: None, update: None, webhook: None, svc_off: vec![], kind_off: vec![], recover: true, quiet: false, from: 23 * 60, to: 7 * 60, urgent: true, slow: [0, 0], voice: Voice::default() } }
}
fn clock(s: &str) -> Option<u32> {
    let (h, m) = s.split_once(':')?;
    if h.len() != 2 || m.len() != 2 { return None; }
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}
fn text(m: u32) -> String { format!("{:02}:{:02}", m / 60, m % 60) }
fn choices(all: &[u64], own: u64, min: u64) -> Vec<u64> {
    let mut v: Vec<u64> = all.iter().copied().filter(|x| *x >= min || *x == 0).chain([own]).collect();
    v.sort(); v.dedup();
    v
}
impl Settings {
    pub fn probe(&self, c: &Config) -> u64 { self.probe.unwrap_or(c.probe_interval_sec) }
    pub fn service(&self, c: &Config) -> u64 { self.service.unwrap_or(c.service_interval_sec) }
    pub fn route(&self, c: &Config) -> i64 { self.route.map_or(c.route_interval_min, |x| x as i64) }
    pub fn update(&self, c: &Config) -> bool { self.update.unwrap_or(c.update_check) }
    pub fn webhook<'a>(&'a self, c: &'a Config) -> &'a str { self.webhook.as_deref().unwrap_or(&c.webhook_url) }
    /// 開始時間等於結束時間代表整天
    fn quiet_at(&self, m: u32) -> bool { self.quiet && if self.from < self.to { (self.from..self.to).contains(&m) } else { m >= self.from || m < self.to } }
    /// 這則事件要不要通知；不論結果都會記錄
    pub fn allows(&self, kind: &str, level: &str, minute: u32) -> bool {
        if self.kind_off.iter().any(|k| k == kind) || (level == "good" && kind != "update" && !self.recover) { return false; }
        !self.quiet_at(minute) || (self.urgent && level == "critical")
    }
    /// 修改一項；回傳錯誤說明
    pub fn set(&mut self, c: &Config, key: &str, value: &str) -> Result<(), &'static str> {
        const BAD: &str = "設定值不正確";
        let on = || match value { "1" => Ok(true), "0" => Ok(false), _ => Err(BAD) };
        let pick = |all: &[u64], own: u64, min: u64| value.parse().ok().filter(|v| choices(all, own, min).contains(v)).ok_or(BAD);
        let toggle = |list: &mut Vec<String>, id: &str| -> Result<(), &'static str> { let on = on()?; list.retain(|x| x != id); if !on { list.push(id.into()); } Ok(()) };
        match key {
            "probe" => { let old = self.probe(c); self.probe = Some(pick(&PROBE, c.probe_interval_sec, 0)?); self.slow[0] = self.slow[0].max(old).max(self.probe(c)); }
            "service" => { let old = self.service(c); self.service = Some(pick(&SERVICE, c.service_interval_sec, c.service_interval_sec)?); self.slow[1] = self.slow[1].max(old).max(self.service(c)); }
            "route" => self.route = Some(pick(&ROUTE, c.route_interval_min.max(0) as u64, 0)?),
            "update" => self.update = Some(on()?),
            "recover" => self.recover = on()?,
            "quiet" => self.quiet = on()?,
            "urgent" => self.urgent = on()?,
            "from" => self.from = clock(value).ok_or(BAD)?,
            "to" => self.to = clock(value).ok_or(BAD)?,
            "voice" => self.voice.on = on()?,
            "voice:full" => self.voice.full = on()?,
            "voice:volume" => self.voice.volume = value.parse().ok().filter(|v| (10..=100).contains(v)).ok_or(BAD)?,
            "voice:rate" => self.voice.rate = value.parse().ok().filter(|v| RATE.contains(v)).ok_or(BAD)?,
            "voice:who" => self.voice.who = Some(value).filter(|v| v.len() <= 300).ok_or(BAD)?.into(),
            "webhook" => {
                let v = value.trim();
                if !v.is_empty() && (v.len() > 2000 || !url::Url::parse(v).is_ok_and(|u| matches!(u.scheme(), "https" | "http") && u.host_str().is_some())) { return Err("請輸入完整網址，例如 https://discord.com/api/webhooks/…"); }
                self.webhook = Some(v.into());
            }
            _ => match key.split_once(':') {
                Some(("kind", id)) if KINDS.iter().any(|k| k.0 == id) => toggle(&mut self.kind_off, id)?,
                Some(("svc", id)) if c.services.iter().any(|s| s.id == id) => toggle(&mut self.svc_off, id)?,
                _ => return Err("沒有這項設定"),
            },
        }
        Ok(())
    }
    /// webhook 網址等同密碼，只回傳主機名稱
    pub fn view(&self, c: &Config) -> Value {
        json!({ "probe": self.probe(c), "service": self.service(c), "route": self.route(c), "update": self.update(c), "recover": self.recover,
            "quiet": self.quiet, "from": text(self.from), "to": text(self.to), "urgent": self.urgent, "voice": self.voice,
            "webhook": url::Url::parse(self.webhook(c)).ok().and_then(|u| u.host_str().map(str::to_string)),
            "choices": { "probe": choices(&PROBE, c.probe_interval_sec, 0), "service": choices(&SERVICE, c.service_interval_sec, c.service_interval_sec), "route": choices(&ROUTE, c.route_interval_min.max(0) as u64, 0) },
            "kinds": KINDS.iter().map(|(id, name, note)| json!({ "id": id, "name": name, "note": note, "on": !self.kind_off.iter().any(|k| k == id) })).collect::<Vec<_>>(),
            "services": c.services.iter().map(|s| json!({ "id": s.id, "name": s.name, "group": s.group, "icon": Some(s.icon.as_deref().unwrap_or(&s.id)).filter(|i| crate::http::has_icon(i)), "on": !self.svc_off.contains(&s.id) })).collect::<Vec<_>>() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cfg() -> Config { crate::config::merge(include_str!("../config.json"), Some(r#"{"webhookUrl":"https://hooks.example/secret"}"#)).unwrap() }
    #[test]
    fn rules() {
        let mut s = Settings { quiet: true, ..Default::default() };
        let at = |s: &Settings, l, h: u32| s.allows("net", l, h * 60);
        assert_eq!([22, 23, 3, 6, 7].map(|h| at(&s, "warning", h)), [true, false, false, false, true], "跨越午夜");
        assert!(at(&s, "critical", 3) && !at(&s, "serious", 3));
        s.urgent = false;
        assert!(!at(&s, "critical", 3));
        (s.from, s.to) = (60 * 9, 60 * 18);
        assert_eq!([8, 9, 17, 18].map(|h| at(&s, "warning", h)), [true, false, false, true]);
        s.to = s.from;
        assert!(!at(&s, "warning", 1) && !at(&s, "warning", 9), "整天");
        s.quiet = false;
        s.kind_off = vec!["svc".into()];
        assert!(!s.allows("svc", "critical", 0) && s.allows("net", "good", 0));
        s.recover = false;
        assert!(!s.allows("net", "good", 0) && s.allows("update", "good", 0));
    }
    #[test]
    fn voice() {
        assert_eq!(spoken("新增海纜障礙：亞太直達海纜 APG", "2026-05-20 斷纜", false), "新增海纜障礙，亞太直達海纜 APG");
        assert_eq!(spoken("Google DNS 改由日本的機房服務", "原本在台灣（台北）。約 30 ms。", true), "Google D N S 改由日本的機房服務。原本在台灣。約 30 毫秒。");
        assert!(spoken("a", &"很長的說明。".repeat(80), true).chars().count() <= 200);
        let (c, mut s) = (cfg(), Settings::default());
        assert!(!s.voice.on, "預設關閉");
        for (k, v) in [("voice", "1"), ("voice:volume", "40"), ("voice:rate", "-3"), ("voice:full", "1")] { assert_eq!(s.set(&c, k, v), Ok(())); }
        assert_eq!((s.voice.on, s.voice.volume, s.voice.rate, s.voice.full), (true, 40, -3, true));
        for (k, v) in [("voice:volume", "0"), ("voice:volume", "101"), ("voice:rate", "9"), ("voice", "x")] { assert!(s.set(&c, k, v).is_err(), "{k}={v}"); }
    }
    #[test]
    fn changes() {
        let (c, mut s) = (cfg(), Settings::default());
        assert_eq!((s.probe(&c), s.webhook(&c)), (30, "https://hooks.example/secret"));
        for (k, v) in [("probe", "120"), ("probe", "30"), ("route", "0"), ("from", "22:30"), ("quiet", "1"), ("kind:svc", "0"), ("svc:line", "0"), ("svc:line", "0"), ("update", "0")] { assert_eq!(s.set(&c, k, v), Ok(()), "{k}={v}"); }
        assert_eq!((s.probe(&c), s.slow[0], s.route(&c), s.from, s.svc_off.len(), s.update(&c)), (30, 120, 0, 1350, 1, false));
        for (k, v) in [("probe", "1"), ("probe", "x"), ("from", "24:00"), ("from", "9:00"), ("to", ""), ("quiet", "yes"), ("kind:zzz", "0"), ("svc:zzz", "0"), ("host", "0.0.0.0"), ("webhook", "javascript:1"), ("webhook", "abc")] { assert!(s.set(&c, k, v).is_err(), "{k}={v}"); }
        let v = s.view(&c).to_string();
        assert!(v.contains("hooks.example") && !v.contains("secret"), "不可外洩 webhook 網址");
        s.set(&c, "webhook", "").unwrap();
        assert_eq!(s.webhook(&c), "");
        assert_eq!(serde_json::from_str::<Settings>("{}").unwrap(), Settings::default());
    }
}
