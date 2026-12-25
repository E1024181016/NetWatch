//! 一鍵更新（電腦版）：下載並核對新版，換檔後由舊版在旁邊確認新版能啟動，不行就換回來
use crate::desktop::wide;
use crate::log;
use crate::util::{http_error, lock, secs, UA};
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::ptr::null;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{CreateEventW, OpenEventW, OpenProcess, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, PROCESS_SYNCHRONIZE};

const MAX: u64 = 100 << 20;
/// 新版啟動後要在這段時間內回報
const PATIENCE: Duration = Duration::from_secs(60);
static BUSY: AtomicBool = AtomicBool::new(false);
static VIEW: Mutex<Value> = Mutex::new(Value::Null);
pub fn view() -> Value { lock(&VIEW).clone() }

/// 換下來的舊版，與原檔放在同一個資料夾
fn aside(exe: &Path) -> PathBuf { exe.with_extension("old.exe") }
fn signal(pid: u32) -> Vec<u16> { wide(&format!("Local\\NetWatch.Updated.{pid}")) }

/// 發行檔的下載網址與雜湊值；網址由版本號組成，不採用回應中的網址
pub fn find(j: &Value, version: &str) -> Result<(String, String, u64), String> {
    let name = format!("NetWatch-{version}.exe");
    if j["tag_name"].as_str() != Some(&format!("v{version}")) { return Err("GitHub 上的最新版本剛剛改變，請再按一次".into()); }
    let a = j["assets"].as_array().into_iter().flatten().find(|a| a["name"] == name.as_str()).ok_or("這個版本沒有提供電腦版檔案")?;
    let hash = a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).filter(|h| h.len() == 64).ok_or("GitHub 沒有提供雜湊值，無法確認檔案是否完整")?;
    let size = a["size"].as_u64().filter(|s| (1 << 20..MAX).contains(s)).ok_or("檔案大小不合理")?;
    Ok((format!("{}/download/v{version}/{name}", crate::update::releases()), hash.to_lowercase(), size))
}
fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
fn download(url: &str, hash: &str, size: u64, to: &Path) -> Result<(), String> {
    let r = ureq::AgentBuilder::new().timeout_connect(secs(15)).timeout_read(secs(30)).build().get(url).set("user-agent", UA).call().map_err(|e| format!("下載失敗：{}", http_error(e)))?;
    let (mut r, mut f) = (r.into_reader().take(size + 1), fs::File::create(to).map_err(|_| "這個資料夾不允許寫入，請到 GitHub 手動下載")?);
    let (mut sum, mut n, mut b, mut last) = (ring::digest::Context::new(&ring::digest::SHA256), 0u64, vec![0u8; 65_536], 101);
    loop {
        let k = r.read(&mut b).map_err(|_| "下載中斷，請再試一次")?;
        if k == 0 { break; }
        f.write_all(&b[..k]).map_err(|e| format!("無法寫入檔案：{e}"))?;
        sum.update(&b[..k]);
        n += k as u64;
        let p = n * 100 / size;
        if p != last { last = p; *lock(&VIEW) = json!({ "step": "下載中", "percent": p }); }
    }
    f.sync_all().map_err(|e| format!("無法寫入檔案：{e}"))?;
    if n != size || hex(sum.finish().as_ref()) != hash { return Err("下載的檔案與 GitHub 上的不一致，已捨棄".into()); }
    Ok(())
}
fn install(version: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (tmp, old) = (exe.with_extension("new.exe"), aside(&exe));
    let (url, hash, size) = find(&crate::update::latest()?, version)?;
    let r = download(&url, &hash, size, &tmp).and_then(|_| {
        *lock(&VIEW) = json!({ "step": "正在重新啟動", "percent": 100 });
        let _ = fs::remove_file(&old);
        // 執行中的程式不能覆寫，但可以改名
        fs::rename(&exe, &old).map_err(|e| format!("無法替換程式檔：{e}"))?;
        let r = fs::rename(&tmp, &exe).and_then(|_| Command::new(&old).arg("--swap").arg(std::process::id().to_string()).arg(&exe).spawn());
        r.map(drop).map_err(|e| { let _ = fs::remove_file(&exe); let _ = fs::rename(&old, &exe); format!("無法替換程式檔：{e}") })
    });
    if r.is_err() { let _ = fs::remove_file(&tmp); }
    r
}
/// done 在換檔完成、可以關閉目前程式時呼叫
pub fn start(version: String, done: fn()) {
    if BUSY.swap(true, SeqCst) { return; }
    *lock(&VIEW) = json!({ "step": "準備下載", "percent": 0 });
    std::thread::spawn(move || match install(&version) {
        Ok(()) => { log!("已下載 {version}，重新啟動"); std::thread::sleep(secs(1)); done(); }
        Err(e) => { log!("更新失敗：{e}"); *lock(&VIEW) = json!({ "error": e }); BUSY.store(false, SeqCst); }
    });
}

/// 防毒軟體可能短暫占用檔案，因此重試
fn retry(f: impl Fn() -> std::io::Result<()>) -> std::io::Result<()> {
    for _ in 0..30 { if f().is_ok() { return Ok(()); } std::thread::sleep(Duration::from_millis(500)); }
    f()
}
/// 新版在期限內回報，且沒有提早結束
fn healthy(c: &mut Child, event: windows_sys::Win32::Foundation::HANDLE) -> bool {
    let t = Instant::now();
    while t.elapsed() < PATIENCE {
        if unsafe { WaitForSingleObject(event, 250) } == WAIT_OBJECT_0 { return true; }
        if !matches!(c.try_wait(), Ok(None)) { return false; }
    }
    false
}
/// 舊版以另一個程序執行：等原本的程式結束，啟動新版並確認正常
pub fn swap(pid: u32, exe: &Path) {
    unsafe { let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid); if !h.is_null() { WaitForSingleObject(h, 30_000); CloseHandle(h); } }
    let event = unsafe { CreateEventW(null(), 1, 0, signal(std::process::id()).as_ptr()) };
    let ok = match Command::new(exe).arg("--updated").arg(std::process::id().to_string()).spawn() {
        Ok(mut c) => { let ok = healthy(&mut c, event); if !ok { let _ = c.kill(); let _ = c.wait(); } ok }
        Err(_) => false,
    };
    if ok { return; }
    log!("新版沒有正常啟動，換回 {}", env!("CARGO_PKG_VERSION"));
    let r = std::env::current_exe().and_then(|me| { retry(|| fs::remove_file(exe))?; retry(|| fs::rename(&me, exe)) }).and_then(|_| Command::new(exe).arg("--reverted").spawn());
    if let Err(e) = r { log!("無法換回舊版：{e}"); crate::desktop::message("更新沒有成功，也無法自動換回舊版。請到 GitHub 重新下載 NetWatch。"); }
}
/// 視窗與監測都啟動後呼叫：回報正常，並清掉換下來的舊檔
pub fn confirm() {
    let mut a = std::env::args().skip_while(|a| a != "--updated").skip(1);
    let pid = a.next().and_then(|p| p.parse().ok());
    std::thread::spawn(move || {
        if let Some(pid) = pid {
            std::thread::sleep(secs(4));
            unsafe { let h = OpenEventW(EVENT_MODIFY_STATE, 0, signal(pid).as_ptr()); if !h.is_null() { SetEvent(h); CloseHandle(h); } }
        }
        let Ok(old) = std::env::current_exe().map(|e| aside(&e)) else { return };
        if old.exists() { let _ = retry(|| fs::remove_file(&old)); }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn assets() {
        let j = |digest: &str| json!({ "tag_name": "v2.8.0", "assets": [{ "name": "NetWatch-2.8.0.exe", "size": 10_000_000, "digest": digest, "browser_download_url": "https://evil.example/x.exe" }] });
        let ok = format!("sha256:{}", "A".repeat(64));
        let (url, hash, size) = find(&j(&ok), "2.8.0").unwrap();
        assert_eq!((url.as_str(), hash, size), ("https://github.com/E1024181016/NetWatch/releases/download/v2.8.0/NetWatch-2.8.0.exe", "a".repeat(64), 10_000_000));
        assert!(find(&j(&ok), "2.7.0").is_err() && find(&j("sha256:12"), "2.8.0").is_err() && find(&j(""), "2.8.0").is_err());
    }
    #[test]
    fn names() { assert_eq!(aside(Path::new("C:\\a\\NetWatch-2.6.0.exe")), Path::new("C:\\a\\NetWatch-2.6.0.old.exe")); }
}
