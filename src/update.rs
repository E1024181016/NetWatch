//! 新版本檢查：查詢 GitHub 的最新發行版
use crate::util::get_json;
use serde_json::{json, Value};

const API: &str = "https://api.github.com/repos/E1024181016/NetWatch/releases";
const SITE: &str = "https://github.com/E1024181016/NetWatch/releases";
/// 除錯版可改連本機的測試伺服器；發行版固定使用 GitHub
#[cfg(debug_assertions)]
fn base(real: &str) -> String { std::env::var("NETWATCH_FEED").unwrap_or(real.into()) }
#[cfg(not(debug_assertions))]
fn base(real: &str) -> String { real.into() }
#[cfg(not(target_os = "android"))]
pub fn releases() -> String { base(SITE) }
pub fn latest() -> Result<Value, String> { get_json(&format!("{}/latest", base(API)), 20) }
fn parts(v: &str) -> Option<[u32; 3]> {
    let mut i = v.strip_prefix('v').unwrap_or(v).split('.').map(|x| x.parse().ok());
    let r = [i.next()??, i.next()??, i.next()??];
    i.next().is_none().then_some(r)
}
pub fn newer(found: &str, mine: &str) -> bool { parts(found).zip(parts(mine)).is_some_and(|(a, b)| a > b) }
/// 網址由版本號組成，不採用回應中的網址
pub fn page(v: &str) -> String { format!("{SITE}/tag/v{v}") }
pub fn parse(j: &Value) -> Result<Value, String> {
    let [a, b, c] = j["tag_name"].as_str().and_then(parts).ok_or("格式已變更")?;
    Ok(json!({ "version": format!("{a}.{b}.{c}") }))
}
pub fn fetch() -> Result<Value, String> { parse(&latest()?) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert!(newer("2.10.0", "2.9.9") && newer("v3.0.0", "2.9.9"));
        for (a, b) in [("2.7.0", "2.7.0"), ("2.6.9", "2.7.0"), ("2.8", "2.7.0"), ("2.8.0-beta", "2.7.0"), ("", "2.7.0")] { assert!(!newer(a, b), "{a}"); }
        assert_eq!(parse(&json!({ "tag_name": "v2.8.1" })).unwrap()["version"], "2.8.1");
        assert!(parse(&json!({ "tag_name": "v2/../../x" })).is_err() && parse(&json!({ "message": "rate limit" })).is_err());
    }
}
