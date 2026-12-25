use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    #[cfg_attr(target_os = "android", allow(dead_code))]
    pub host: String,
    #[cfg_attr(target_os = "android", allow(dead_code))]
    pub port: u16,
    pub probe_interval_sec: u64,
    pub dns_interval_sec: u64,
    #[serde(default = "d15")]
    pub route_interval_min: i64,
    pub retention_days: i64,
    #[serde(default)]
    pub webhook_url: String,
    #[serde(default = "yes")]
    pub update_check: bool,
    pub regions: Vec<Region>,
    pub dns: Dns,
    #[serde(default)]
    pub blocking: Blocking,
    #[serde(default = "d60")]
    pub service_interval_sec: u64,
    #[serde(default)]
    pub services: Vec<Service>,
}
fn yes() -> bool { true }
fn d15() -> i64 { 15 }
fn d60() -> u64 { 60 }
fn d180() -> u64 { 180 }

#[derive(Deserialize, Clone)]
pub struct Region {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub domestic: bool,
    pub targets: Vec<Target>,
}
#[derive(Deserialize, Clone)]
pub struct Target {
    pub id: String,
    pub icon: Option<String>,
    pub name: String,
    pub host: String,
    pub port: Option<u16>,
    #[serde(skip)]
    pub region: String,
}
#[derive(Deserialize, Clone)]
pub struct Dns {
    pub domains: Vec<String>,
    pub resolvers: Vec<Resolver>,
    #[serde(default)]
    pub authoritative: Vec<Resolver>,
}
#[derive(Deserialize, Clone, Default)]
#[serde(default)]
pub struct Resolver {
    pub id: String,
    pub icon: Option<String>,
    pub org: Option<String>,
    pub site: Option<String>,
    pub name: String,
    pub ip: Option<String>,
    pub host: Option<String>,
    pub zone: String,
    pub group: String,
    pub locate: Option<String>,
    #[serde(skip)]
    pub system: bool,
}
#[derive(Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Blocking {
    #[serde(default = "d180")]
    pub interval_sec: u64,
    pub extra_resolvers: Vec<Resolver>,
    pub platforms: Vec<Platform>,
}
#[derive(Deserialize, Clone)]
pub struct Platform {
    pub name: String,
    pub domain: String,
    pub icon: Option<String>,
}
#[derive(Deserialize, Clone)]
pub struct Service {
    pub id: String,
    pub name: String,
    pub group: String,
    pub host: String,
    pub path: Option<String>,
    pub icon: Option<String>,
    pub official: Option<Official>,
}
#[derive(Deserialize, Clone)]
pub struct Official {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub scope: Option<String>,
    #[serde(default)]
    pub orgs: Vec<String>,
    #[serde(default)]
    pub product: String,
}

/// 私人設定只覆蓋同名項目
pub fn merge(base: &str, local: Option<&str>) -> Result<Config, String> {
    let strip = |s: &str| s.trim_start_matches('\u{feff}').to_string();
    let mut v: Value = serde_json::from_str(&strip(base)).map_err(|e| format!("config.json：{e}"))?;
    if let Some(l) = local {
        let l: Value = serde_json::from_str(&strip(l)).map_err(|e| format!("config.local.json：{e}"))?;
        for (k, x) in l.as_object().ok_or("config.local.json 必須是物件")? { v[k] = x.clone(); }
    }
    let mut c: Config = serde_json::from_value(v).map_err(|e| format!("設定內容有誤：{e}"))?;
    for r in &mut c.regions { for t in &mut r.targets { t.region = r.id.clone(); } }
    // 0 會讓排程不停執行
    c.probe_interval_sec = c.probe_interval_sec.max(5);
    c.dns_interval_sec = c.dns_interval_sec.max(5);
    c.service_interval_sec = c.service_interval_sec.max(15);
    c.blocking.interval_sec = c.blocking.interval_sec.max(30);
    Ok(c)
}
