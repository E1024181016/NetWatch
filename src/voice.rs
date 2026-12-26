//! 語音播報：以 Windows 內建的中文語音唸出通知，不需連網
use crate::{log, util::lock};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{w, Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Media::Speech::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED};

struct Job { text: String, how: crate::settings::Voice, at: Instant, turn: u32, done: Option<Sender<Result<(), String>>> }
static QUEUE: Mutex<Option<Sender<Job>>> = Mutex::new(None);
/// 每次要求停止就加一，較早排入的一律不唸
static TURN: AtomicU32 = AtomicU32::new(0);
const NONE: &str = "這台電腦沒有中文語音。請到 Windows 設定的「時間與語言」→「語音」新增";

fn token_text(p: windows::core::Result<PWSTR>) -> Option<String> { let p = p.ok()?; unsafe { let s = p.to_string().ok(); CoTaskMemFree(Some(p.0 as _)); s } }
/// 台灣語音在前；較新的語音與舊版語音分放兩處，同名的只取新版
fn tokens() -> Vec<(String, String, ISpObjectToken)> {
    let mut out: Vec<(String, String, ISpObjectToken)> = vec![];
    unsafe {
        for lang in [w!("Language=404"), w!("Language=804")] {
            for place in [w!("HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Speech_OneCore\\Voices"), w!("HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Speech\\Voices")] {
                let Ok(c) = CoCreateInstance::<_, ISpObjectTokenCategory>(&SpObjectTokenCategory, None, CLSCTX_ALL) else { continue };
                if c.SetId(place, false).is_err() { continue; }
                let Ok(e) = c.EnumTokens(lang, PCWSTR::null()) else { continue };
                loop {
                    let mut t = None;
                    if e.Next(1, &mut t, None).is_err() { break; }
                    let Some(t) = t else { break };
                    let (Some(id), Some(name)) = (token_text(t.GetId()), token_text(t.GetStringValue(PCWSTR::null()))) else { continue };
                    let name = short(&name);
                    if !out.iter().any(|x| x.1 == name) { out.push((id, name, t)); }
                }
            }
        }
    }
    out
}
/// 「Microsoft Yating - Chinese (Traditional, Taiwan)」→「雅婷」
fn short(s: &str) -> String {
    let n = s.trim_start_matches("Microsoft ").split(" - ").next().unwrap_or(s).trim_end_matches(" Desktop").trim();
    [("Yating", "雅婷"), ("Hanhan", "涵涵"), ("Zhiwei", "志威"), ("Huihui", "慧慧"), ("Yaoyao", "瑤瑤"), ("Kangkang", "康康")].iter().find(|x| x.0 == n).map_or(n, |x| x.1).to_string()
}
fn init() { unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); } }
/// 可用的中文語音（代號與名稱）
pub fn voices() -> Vec<(String, String)> { std::thread::spawn(|| { init(); tokens().into_iter().map(|t| (t.0, t.1)).collect() }).join().unwrap_or_default() }

fn speak(j: &Job) -> Result<(), String> {
    let bad = |e: windows::core::Error| if matches!(e.code().0 as u32, 0x8004503A | 0x88890004 | 0x80070490) { "找不到可用的喇叭或耳機".to_string() } else { format!("無法播放語音（{:08X}）", e.code().0) };
    unsafe {
        let all = tokens();
        let v: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL).map_err(bad)?;
        let pick = all.iter().find(|t| t.0 == j.how.who).or(all.first()).ok_or(NONE)?;
        v.SetVoice(&pick.2).map_err(bad)?;
        v.SetVolume(j.how.volume.min(100) as u16).map_err(bad)?;
        v.SetRate(j.how.rate).map_err(bad)?;
        v.Speak(&HSTRING::from(j.text.as_str()), (SPF_ASYNC.0 | SPF_IS_NOT_XML.0) as u32, None).map_err(bad)?;
        // 裝置的問題在開始播放後才會回報
        let mut first = true;
        while (v.vtable().WaitUntilDone)(v.as_raw(), if first { 400 } else { 150 }).0 == 1 {
            if first { first = false; if let Some(d) = &j.done { let _ = d.send(Ok(())); } }
            if TURN.load(SeqCst) != j.turn || j.at.elapsed() > Duration::from_secs(120) { let _ = v.Speak(PCWSTR::null(), SPF_PURGEBEFORESPEAK.0 as u32, None); break; }
        }
        let mut st = SPVOICESTATUS::default();
        if v.GetStatus(&mut st, std::ptr::null_mut()).is_ok() && st.hrLastResult.is_err() { return Err(bad(st.hrLastResult.into())); }
    }
    Ok(())
}
fn work(rx: Receiver<Job>) {
    init();
    for j in rx {
        if j.turn != TURN.load(SeqCst) || j.at.elapsed() > Duration::from_secs(60) { continue; } // 太晚唸反而造成誤會
        let r = speak(&j);
        if let Err(e) = &r { log!("語音播報失敗：{e}"); }
        if let Some(d) = &j.done { let _ = d.send(r); }
    }
}
fn push(j: Job) {
    let mut q = lock(&QUEUE);
    let tx = q.get_or_insert_with(|| { let (tx, rx) = channel(); std::thread::spawn(|| work(rx)); tx });
    if let Err(e) = tx.send(j) { *q = None; drop(q); push(e.0); }
}
pub fn say(text: &str, how: &crate::settings::Voice) { push(Job { text: text.into(), how: how.clone(), at: Instant::now(), turn: TURN.load(SeqCst), done: None }); }
/// 試聽：立刻改唸這一句，開始播放或失敗後回傳
pub fn try_say(text: &str, how: &crate::settings::Voice) -> Result<(), String> {
    let (tx, rx) = channel();
    stop();
    push(Job { text: text.into(), how: how.clone(), at: Instant::now(), turn: TURN.load(SeqCst), done: Some(tx) });
    rx.recv_timeout(Duration::from_secs(8)).unwrap_or_else(|_| Err("語音沒有回應".into()))
}
pub fn stop() { TURN.fetch_add(1, SeqCst); }

#[cfg(test)]
mod tests {
    #[test]
    fn names() {
        assert_eq!(super::short("Microsoft Yating - Chinese (Traditional, Taiwan)"), "雅婷");
        assert_eq!(super::short("Microsoft Hanhan Desktop - Chinese (Taiwan)"), "涵涵");
        assert_eq!(super::short("Other Voice"), "Other Voice");
    }
}
