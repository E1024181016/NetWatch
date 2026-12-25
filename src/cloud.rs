//! 雲端業者公布的位址清單：分辨「Anycast 入口」（同一個 IP 在各地都有，後面的伺服器看不到）與固定機房。
//! 清單整份下載後在本機比對，不會把要查的位址送出去
use crate::routes::Place;
use crate::tables::get;
use crate::util::{get_json, par};
use serde_json::{json, Value};
use std::net::Ipv4Addr;

const GOOGLE: &str = "https://www.gstatic.com/ipranges/cloud.json";
const AWS: &str = "https://ip-ranges.amazonaws.com/ip-ranges.json";
const ENTRY: &str = "*";
/// 整個網路都是 Anycast 入口的業者：Cloudflare、Fastly
const ENTRY_ASN: [u32; 2] = [13335, 54113];
/// 機房代號對應城市；Google 以 g:、AWS 以 a: 開頭
static REGION: &[(&str, (&str, &str, [f64; 2]))] = &[
    ("g:asia-east1", ("彰化", "tw", [120.5, 24.1])), ("g:asia-east2", ("香港", "hk", [114.2, 22.3])), ("g:asia-northeast1", ("東京", "jp", [139.7, 35.7])), ("g:asia-northeast2", ("大阪", "jp", [135.5, 34.7])),
    ("g:asia-northeast3", ("首爾", "kr", [127.0, 37.6])), ("g:asia-south1", ("孟買", "in", [72.9, 19.1])), ("g:asia-south2", ("德里", "in", [77.2, 28.6])), ("g:asia-southeast1", ("新加坡", "sg", [103.8, 1.35])),
    ("g:asia-southeast2", ("雅加達", "id", [106.8, -6.2])), ("g:australia-southeast1", ("雪梨", "au", [151.2, -33.9])), ("g:australia-southeast2", ("墨爾本", "au", [145.0, -37.8])),
    ("g:europe-central2", ("華沙", "pl", [21.0, 52.2])), ("g:europe-north1", ("哈米納", "fi", [27.2, 60.6])), ("g:europe-southwest1", ("馬德里", "es", [-3.7, 40.4])), ("g:europe-west1", ("聖吉斯蘭", "be", [3.8, 50.45])),
    ("g:europe-west2", ("倫敦", "gb", [-0.1, 51.5])), ("g:europe-west3", ("法蘭克福", "de", [8.7, 50.1])), ("g:europe-west4", ("埃姆斯哈文", "nl", [6.8, 53.4])), ("g:europe-west6", ("蘇黎世", "ch", [8.5, 47.4])),
    ("g:europe-west8", ("米蘭", "it", [9.2, 45.5])), ("g:europe-west9", ("巴黎", "fr", [2.35, 48.9])), ("g:europe-west10", ("柏林", "de", [13.4, 52.5])), ("g:europe-west12", ("杜林", "it", [7.7, 45.1])),
    ("g:me-west1", ("特拉維夫", "il", [34.8, 32.1])), ("g:me-central1", ("杜哈", "qa", [51.5, 25.3])), ("g:africa-south1", ("約翰尼斯堡", "za", [28.0, -26.2])),
    ("g:northamerica-northeast1", ("蒙特婁", "ca", [-73.6, 45.5])), ("g:northamerica-northeast2", ("多倫多", "ca", [-79.4, 43.7])), ("g:southamerica-east1", ("聖保羅", "br", [-46.6, -23.5])), ("g:southamerica-west1", ("聖地牙哥（智利）", "cl", [-70.7, -33.4])),
    ("g:us-central1", ("愛荷華", "us", [-95.9, 41.3])), ("g:us-east1", ("南卡羅來納", "us", [-80.0, 33.2])), ("g:us-east4", ("維吉尼亞", "us", [-77.5, 39.0])), ("g:us-east5", ("哥倫布", "us", [-83.0, 40.0])),
    ("g:us-south1", ("達拉斯", "us", [-96.8, 32.8])), ("g:us-west1", ("奧勒岡", "us", [-121.2, 45.6])), ("g:us-west2", ("洛杉磯", "us", [-118.2, 34.05])), ("g:us-west3", ("鹽湖城", "us", [-111.9, 40.8])), ("g:us-west4", ("拉斯維加斯", "us", [-115.1, 36.2])),
    ("a:ap-east-1", ("香港", "hk", [114.2, 22.3])), ("a:ap-east-2", ("台北", "tw", [121.5, 25.0])), ("a:ap-northeast-1", ("東京", "jp", [139.7, 35.7])), ("a:ap-northeast-2", ("首爾", "kr", [127.0, 37.6])), ("a:ap-northeast-3", ("大阪", "jp", [135.5, 34.7])),
    ("a:ap-south-1", ("孟買", "in", [72.9, 19.1])), ("a:ap-south-2", ("海德拉巴", "in", [78.5, 17.4])), ("a:ap-southeast-1", ("新加坡", "sg", [103.8, 1.35])), ("a:ap-southeast-2", ("雪梨", "au", [151.2, -33.9])),
    ("a:ap-southeast-3", ("雅加達", "id", [106.8, -6.2])), ("a:ap-southeast-4", ("墨爾本", "au", [145.0, -37.8])), ("a:ap-southeast-5", ("吉隆坡", "my", [101.7, 3.1])), ("a:ap-southeast-7", ("曼谷", "th", [100.5, 13.75])),
    ("a:cn-north-1", ("北京", "cn", [116.4, 39.9])), ("a:cn-northwest-1", ("寧夏", "cn", [105.2, 37.5])), ("a:ca-central-1", ("蒙特婁", "ca", [-73.6, 45.5])), ("a:ca-west-1", ("卡加利", "ca", [-114.1, 51.0])),
    ("a:eu-central-1", ("法蘭克福", "de", [8.7, 50.1])), ("a:eu-central-2", ("蘇黎世", "ch", [8.5, 47.4])), ("a:eu-north-1", ("斯德哥爾摩", "se", [18.1, 59.3])), ("a:eu-south-1", ("米蘭", "it", [9.2, 45.5])), ("a:eu-south-2", ("薩拉戈薩", "es", [-0.9, 41.65])),
    ("a:eu-west-1", ("都柏林", "ie", [-6.3, 53.3])), ("a:eu-west-2", ("倫敦", "gb", [-0.1, 51.5])), ("a:eu-west-3", ("巴黎", "fr", [2.35, 48.9])), ("a:il-central-1", ("特拉維夫", "il", [34.8, 32.1])), ("a:me-central-1", ("阿聯", "ae", [54.9, 24.9])), ("a:ap-southeast-6", ("奧克蘭", "nz", [174.8, -36.85])), ("a:me-south-1", ("巴林", "bh", [50.6, 26.2])),
    ("a:af-south-1", ("開普敦", "za", [18.4, -33.9])), ("a:mx-central-1", ("克雷塔羅", "mx", [-100.4, 20.6])), ("a:sa-east-1", ("聖保羅", "br", [-46.6, -23.5])),
    ("a:us-east-1", ("維吉尼亞", "us", [-77.5, 39.0])), ("a:us-east-2", ("俄亥俄", "us", [-83.0, 40.0])), ("a:us-west-1", ("舊金山", "us", [-122.4, 37.8])), ("a:us-west-2", ("奧勒岡", "us", [-121.2, 45.6])),
];

#[cfg(test)]
pub fn ids() -> impl Iterator<Item = &'static str> { REGION.iter().map(|r| &r.0[2..]) }

type Row = (u32, u8, String);
/// 依位址排序，各網段彼此不重疊或完全包含
#[derive(Default)]
pub struct Nets(Vec<Row>);
#[derive(Debug, Default, PartialEq)]
pub struct Found { pub entry: bool, pub place: Option<Place> }

fn end(r: &Row) -> u32 { r.0 | u32::MAX.checked_shr(r.1 as u32).unwrap_or(0) }
fn cidr(s: &str) -> Option<(u32, u8)> {
    let (a, l) = s.split_once('/')?;
    let l = l.parse().ok().filter(|l| *l <= 32)?;
    Some((a.parse::<Ipv4Addr>().ok()?.into(), l))
}
/// 去掉已被相同標示的大網段包含的部分，約剩原本的一小部分
fn squeeze(mut v: Vec<Row>) -> Vec<Row> {
    v.sort();
    v.dedup_by_key(|r| (r.0, r.1));
    let (mut out, mut up): (Vec<Row>, Vec<Row>) = (vec![], vec![]);
    for r in v {
        while up.last().is_some_and(|u| end(u) < r.0) { up.pop(); }
        if up.last().is_some_and(|u| u.2 == r.2) { continue; }
        up.push(r.clone());
        out.push(r);
    }
    out
}
fn parse(google: &Value, aws: &Value) -> Result<Value, String> {
    let rows = |v: &Value| v["prefixes"].as_array().cloned().unwrap_or_default();
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    let g = rows(google).into_iter().filter_map(|p| { let (a, l) = cidr(&s(&p, "ipv4Prefix"))?; let r = s(&p, "scope"); Some((a, l, if r == "global" { ENTRY.into() } else { format!("g:{r}") })) }).collect::<Vec<_>>();
    // 設在其他城市的小型機房，地區代號與所在地不符，留空表示不知道
    let a = rows(aws).into_iter().filter_map(|p| { let (a, l) = cidr(&s(&p, "ip_prefix"))?; let r = s(&p, "region"); Some((a, l, if r == "GLOBAL" { ENTRY.into() } else if s(&p, "network_border_group") != r { String::new() } else { format!("a:{r}") })) }).collect::<Vec<_>>();
    if g.is_empty() || a.is_empty() { return Err("格式已變更".into()); }
    Ok(json!(squeeze(g.into_iter().chain(a).collect())))
}
pub fn fetch() -> Result<Value, String> {
    let mut r = par(&[GOOGLE, AWS], |u| get_json(u, 60)).into_iter().collect::<Result<Vec<_>, _>>()?;
    let (a, g) = (r.pop().unwrap_or_default(), r.pop().unwrap_or_default());
    parse(&g, &a)
}
impl Nets {
    pub fn new(v: &Value) -> Self { Self(serde_json::from_value(v.clone()).unwrap_or_default()) }
    pub fn find(&self, ip: &str, asn: Option<u32>) -> Found {
        if asn.is_some_and(|a| ENTRY_ASN.contains(&a)) { return Found { entry: true, place: None }; }
        let Some(r) = self.region(ip) else { return Found::default() };
        Found { entry: r == ENTRY, place: get(REGION, r).map(|(c, cc, at)| Place { city: Some(c.into()), cc: Some(cc.into()), at: Some(at) }) }
    }
    /// 位址所屬的地區代號，例如 g:asia-east1
    pub fn region(&self, ip: &str) -> Option<&str> {
        let ip = ip.parse::<Ipv4Addr>().map(u32::from).ok()?;
        // 由最接近的起點往前找，第一個包含此位址的就是最小的網段；往前最多到同一個 /8
        let n = self.0.partition_point(|r| r.0 <= ip);
        self.0[..n].iter().rev().take_while(|r| r.0 >> 24 == ip >> 24).find(|r| end(r) >= ip).map(|r| r.2.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lists() {
        let g = json!({ "prefixes": [{ "ipv4Prefix": "34.149.0.0/16", "scope": "global" }, { "ipv4Prefix": "34.80.0.0/15", "scope": "asia-east1" }, { "ipv6Prefix": "2600::/44", "scope": "global" }] });
        let p = |ip: &str, r: &str, b: &str| json!({ "ip_prefix": ip, "region": r, "network_border_group": b });
        let a = json!({ "prefixes": [p("3.64.0.0/12", "eu-central-1", "eu-central-1"), p("3.78.204.0/22", "eu-central-1", "eu-central-1"), p("3.70.1.0/24", "eu-central-1", "eu-central-1-ham-1"), p("54.192.0.0/16", "GLOBAL", "GLOBAL")] });
        let v = parse(&g, &a).unwrap();
        assert_eq!(v.as_array().unwrap().len(), 5, "被包含的相同網段要去掉");
        let n = Nets::new(&v);
        let city = |ip: &str| n.find(ip, None).place.and_then(|p| p.city);
        assert!(n.find("34.149.74.63", Some(396982)).entry && n.find("54.192.248.80", None).entry && n.find("104.18.15.151", Some(13335)).entry);
        assert_eq!((city("34.81.255.255").as_deref(), city("3.78.207.228").as_deref(), city("3.70.1.9"), city("3.70.2.0").as_deref()), (Some("彰化"), Some("法蘭克福"), None, Some("法蘭克福")));
        assert_eq!((n.find("34.82.0.0", None), n.find("1.1.1.1", None), n.find("2606::1", None)), (Found::default(), Found::default(), Found::default()));
        assert!(parse(&g, &json!({})).is_err());
    }
}
