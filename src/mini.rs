//! 桌面小視窗：直接以 Windows 繪製，不載入網頁元件，關掉主畫面後仍可查看狀態
use crate::desktop::{level_icon, wide};
use crate::engine::{Engine, Glance};
use crate::os;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Instant;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub enum Ask { Main, Close }
/// 使用者的設定；at 為自己拖曳後的位置
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Options { pub on: bool, at: Option<(i32, i32)>, full: bool, clear: bool }

pub static OPEN: AtomicBool = AtomicBool::new(false);
const WIDTH: i32 = 268;
const PAD: i32 = 12;
const RELAYOUT: u32 = WM_APP + 2;
const fn rgb(r: u32, g: u32, b: u32) -> u32 { r | g << 8 | b << 16 }
const BACK: u32 = rgb(7, 19, 31);
const LINE: u32 = rgb(28, 74, 104);
const INK: u32 = rgb(232, 244, 255);
const DIM: u32 = rgb(146, 171, 189);

struct Mini { hwnd: HWND, engine: Arc<Engine>, ask: fn(Ask), opt: Options, now: Glance, count: Option<(os::Counters, Instant)>, rate: Option<(f64, f64)>, icon: (String, i32, HICON), fonts: (i32, [HFONT; 4]) }
thread_local! { static MINI: RefCell<Option<Mini>> = const { RefCell::new(None) }; }
fn with<R>(f: impl FnOnce(&mut Mini) -> R) -> Option<R> { MINI.with(|m| m.try_borrow_mut().ok()?.as_mut().map(f)) }

/// 平常顯示台灣、日本與美國西岸；其他地區異常時優先顯示異常的
fn pick(l: &[(String, String, bool, &'static str, Option<f64>)], full: bool) -> Vec<usize> {
    if full { return (0..l.len()).collect(); }
    let bad = |s: &str| matches!(s, "down" | "degraded");
    let mut v: Vec<usize> = vec![];
    let mut add = |f: &dyn Fn(usize) -> bool| for i in 0..l.len() { if v.len() < 3 && f(i) && !v.contains(&i) { v.push(i); } };
    add(&|i| l[i].2);
    add(&|i| bad(l[i].3));
    add(&|i| matches!(l[i].0.as_str(), "jp" | "us"));
    add(&|_| true);
    v.sort();
    v
}
pub fn size(mut v: f64) -> String {
    let mut u = 0;
    while v >= 1000.0 && u < 4 { v /= 1000.0; u += 1; }
    format!("{} {}/秒", if v >= 100.0 || u == 0 { format!("{v:.0}") } else { format!("{v:.1}") }, ["B", "KB", "MB", "GB", "TB"][u])
}
/// 靠近邊緣時貼齊
fn snap(r: &mut RECT, work: &RECT, near: i32) {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if (r.left - work.left).abs() < near { r.left = work.left } else if (work.right - r.right).abs() < near { r.left = work.right - w }
    if (r.top - work.top).abs() < near { r.top = work.top } else if (work.bottom - r.bottom).abs() < near { r.top = work.bottom - h }
    (r.right, r.bottom) = (r.left + w, r.top + h);
}
/// 螢幕變小或更換時，拉回看得到的範圍
fn inside(x: i32, y: i32, w: i32, h: i32, work: &RECT) -> (i32, i32) { (x.min(work.right - w).max(work.left), y.min(work.bottom - h).max(work.top)) }
fn work_area(r: &RECT) -> RECT {
    unsafe {
        let mut i: MONITORINFO = std::mem::zeroed();
        i.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromRect(r, MONITOR_DEFAULTTONEAREST), &mut i);
        i.rcWork
    }
}

impl Mini {
    fn px(&self, v: i32) -> i32 { v * self.fonts.0 / 96 }
    fn dpi(&mut self) {
        let d = unsafe { GetDpiForWindow(self.hwnd) }.max(96) as i32;
        if d == self.fonts.0 { return; }
        unsafe {
            for f in self.fonts.1 { if !f.is_null() { DeleteObject(f as _); } }
            let face = wide("Microsoft JhengHei UI");
            // 標題、說明、數值、網速
            self.fonts = (d, [(15, 700), (12, 400), (16, 700), (13, 400)].map(|(s, w)| CreateFontW(-s * d / 96, 0, 0, 0, w, 0, 0, 0, DEFAULT_CHARSET as _, 0, 0, CLEARTYPE_QUALITY as _, 0, face.as_ptr())));
        }
    }
    /// 量高度與實際繪製共用同一段，避免兩者不一致
    unsafe fn draw(&self, dc: HDC, paint: bool) -> i32 {
        unsafe {
            let (w, pad) = (self.px(WIDTH), self.px(PAD));
            let text = |s: &str, font: usize, color: u32, x: i32, y: i32, width: i32, flags: u32| -> i32 {
                let (s, mut r) = (wide(s), RECT { left: x, top: y, right: x + width, bottom: y });
                SelectObject(dc, self.fonts.1[font] as _);
                let f = flags | DT_NOPREFIX;
                let h = DrawTextW(dc, s.as_ptr(), -1, &mut r, f | DT_CALCRECT);
                if paint { r.right = x + width; r.bottom = y + h; SetTextColor(dc, color); DrawTextW(dc, s.as_ptr(), -1, &mut r, f); }
                h
            };
            let mut y = pad;
            let n = self.px(18);
            if paint { DrawIconEx(dc, pad, y + self.px(1), self.icon.2, n, n, 0, null_mut(), DI_NORMAL); }
            let x = pad + n + self.px(8);
            y += text(&self.now.title, 0, INK, x, y, w - x - pad, DT_WORDBREAK | DT_EDITCONTROL).max(n + self.px(2)) + self.px(8);
            let cell = (w - pad * 2) / 3;
            for row in pick(&self.now.regions, self.opt.full).chunks(3) {
                let mut h = 0;
                for (i, k) in row.iter().enumerate() {
                    let (_, name, _, state, ms) = &self.now.regions[*k];
                    let x = pad + cell * i as i32;
                    let a = text(name, 1, DIM, x, y, cell, DT_SINGLELINE);
                    // 顏色之外也用文字或符號表示
                    let (v, c) = match (*state, ms) { ("down", _) => ("中斷".into(), rgb(255, 110, 112)), (_, None) => ("—".into(), DIM), ("degraded", Some(m)) => (format!("▲{} ms", m.round()), rgb(251, 179, 21)), (_, Some(m)) => (format!("{} ms", m.round()), INK) };
                    h = h.max(a + text(&v, 2, c, x, y + a, cell, DT_SINGLELINE));
                }
                y += h + self.px(6);
            }
            y += self.px(2);
            if paint { let b = CreateSolidBrush(LINE); FillRect(dc, &RECT { left: pad, top: y, right: w - pad, bottom: y + 1 }, b); DeleteObject(b as _); }
            y += self.px(7);
            let half = (w - pad * 2) / 2;
            let (rx, tx) = self.rate.map_or(("—".to_string(), "—".to_string()), |r| (size(r.0), size(r.1)));
            text(&format!("↑ {tx}"), 3, INK, pad + half, y, half, DT_SINGLELINE);
            y += text(&format!("↓ {rx}"), 3, INK, pad, y, half, DT_SINGLELINE);
            y + pad - self.px(2)
        }
    }
    fn refresh(&mut self) -> bool {
        let now = self.engine.glance();
        let c = os::read_counters();
        // 換網卡或計數歸零時該次不計
        let rate = c.as_ref().zip(self.count.as_ref()).filter(|(c, (p, _))| c.name == p.name && c.rx >= p.rx && c.tx >= p.tx).map(|(c, (p, t))| { let s = t.elapsed().as_secs_f64().max(0.2); ((c.rx - p.rx) as f64 / s, (c.tx - p.tx) as f64 / s) });
        self.count = c.map(|c| (c, Instant::now()));
        let same = now == self.now && rate == self.rate;
        (self.now, self.rate) = (now, rate);
        !same
    }
    fn fresh_icon(&mut self) {
        let n = self.px(18);
        if self.icon.0 == self.now.level && self.icon.1 == n { return; }
        let old = std::mem::replace(&mut self.icon, (self.now.level.clone(), n, level_icon(&self.now.level, n)));
        if !old.2.is_null() { unsafe { DestroyIcon(old.2); } }
    }
    /// 依內容決定高度並放到正確位置；回傳視窗與位置，由呼叫端在釋放借用後套用
    fn place(&mut self) -> (HWND, i32, i32, i32, i32, u8) {
        self.dpi();
        self.fresh_icon();
        let (w, h) = unsafe { let dc = GetDC(self.hwnd); let h = self.draw(dc, false); ReleaseDC(self.hwnd, dc); (self.px(WIDTH), h) };
        let (x, y) = match self.opt.at {
            Some((x, y)) => inside(x, y, w, h, &work_area(&RECT { left: x, top: y, right: x + w, bottom: y + h })),
            None => { let a = work_area(&RECT { left: 0, top: 0, right: 1, bottom: 1 }); let m = self.px(16); (a.right - w - m, a.bottom - h - m) }
        };
        (self.hwnd, x, y, w, h, if self.opt.clear { 175 } else { 245 })
    }
    fn save(&self) { self.engine.db.set("mini", &self.opt); }
}
impl Drop for Mini { fn drop(&mut self) { unsafe { for f in self.fonts.1 { DeleteObject(f as _); } DestroyIcon(self.icon.2); } } }

fn update(force: bool) {
    let Some(Some((h, x, y, w, t, alpha))) = with(|m| (m.refresh() || force).then(|| m.place())) else { return };
    unsafe {
        SetLayeredWindowAttributes(h, 0, alpha, LWA_ALPHA);
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(h, &mut r);
        // 拖曳中不移動；內容沒變高時也不必動
        if force || r.bottom - r.top != t { SetWindowPos(h, HWND_TOPMOST, x, y, w, t, SWP_NOACTIVATE); }
        InvalidateRect(h, null(), 0);
    }
}
unsafe fn paint(h: HWND) {
    unsafe {
        let mut p: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(h, &mut p);
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(h, &mut r);
        // 先畫在記憶體再一次貼上，避免閃爍
        let (mem, bmp) = (CreateCompatibleDC(dc), CreateCompatibleBitmap(dc, r.right, r.bottom));
        let old = SelectObject(mem, bmp as _);
        let (back, line) = (CreateSolidBrush(BACK), CreateSolidBrush(LINE));
        FillRect(mem, &r, back);
        FrameRect(mem, &r, line);
        SetBkMode(mem, TRANSPARENT as _);
        with(|m| m.draw(mem, true));
        SelectObject(mem, GetStockObject(SYSTEM_FONT));
        BitBlt(dc, 0, 0, r.right, r.bottom, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old);
        DeleteObject(bmp as _);
        DeleteDC(mem);
        DeleteObject(back as _);
        DeleteObject(line as _);
        EndPaint(h, &p);
    }
}
unsafe fn menu(h: HWND) {
    let Some((opt, ask)) = with(|m| (m.opt.clone(), m.ask)) else { return };
    unsafe {
        let (m, mut p) = (CreatePopupMenu(), POINT { x: 0, y: 0 });
        let add = |f, id, s: &str| { AppendMenuW(m, f, id, wide(s).as_ptr()); };
        let tick = |on| if on { MF_CHECKED } else { MF_STRING };
        add(MF_STRING, 1, "開啟 NetWatch");
        add(MF_SEPARATOR, 0, "");
        add(tick(opt.full), 2, "顯示全部地區");
        add(tick(opt.clear), 3, "半透明");
        add(MF_SEPARATOR, 0, "");
        add(MF_STRING, 4, "關閉小視窗");
        SetMenuDefaultItem(m, 1, 0);
        GetCursorPos(&mut p);
        SetForegroundWindow(h);
        let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, 0, h, null());
        PostMessageW(h, WM_NULL, 0, 0);
        DestroyMenu(m);
        match c {
            1 => ask(Ask::Main),
            4 => ask(Ask::Close),
            2 | 3 => { with(|m| { if c == 2 { m.opt.full = !m.opt.full } else { m.opt.clear = !m.opt.clear } m.save(); }); update(true); }
            _ => {}
        }
    }
}
unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => { paint(h); 0 }
            WM_ERASEBKGND => 1,
            WM_TIMER => { update(false); 0 }
            // 整個視窗都可拖曳
            WM_NCHITTEST => HTCAPTION as _,
            WM_NCLBUTTONDBLCLK => { if let Some(a) = with(|m| m.ask) { a(Ask::Main); } 0 }
            WM_NCRBUTTONUP | WM_CONTEXTMENU => { menu(h); 0 }
            WM_NCRBUTTONDOWN => 0,
            WM_MOUSEACTIVATE => MA_NOACTIVATE as _,
            WM_MOVING => { let r = &mut *(l as *mut RECT); let a = work_area(r); snap(r, &a, 14 * GetDpiForWindow(h) as i32 / 96); 1 }
            WM_EXITSIZEMOVE => { let mut r: RECT = std::mem::zeroed(); GetWindowRect(h, &mut r); with(|m| { m.opt.at = Some((r.left, r.top)); m.save(); }); 0 }
            // 這些訊息可能在移動視窗的途中送來，延後處理
            WM_DPICHANGED | WM_DISPLAYCHANGE => { PostMessageW(h, RELAYOUT, 0, 0); 0 }
            WM_SETTINGCHANGE => { if w == SPI_SETWORKAREA as usize { PostMessageW(h, RELAYOUT, 0, 0); } 0 }
            RELAYOUT => { update(true); 0 }
            _ => DefWindowProcW(h, msg, w, l),
        }
    }
}
/// 只能在視窗執行緒呼叫
pub fn set(engine: &Arc<Engine>, on: bool, ask: fn(Ask)) {
    let mut opt: Options = engine.db.get("mini").map(|x| x.0).unwrap_or_default();
    if opt.on != on { opt.on = on; engine.db.set("mini", &opt); }
    OPEN.store(on, SeqCst);
    engine.set_mini(on);
    let old = MINI.with(|m| m.try_borrow_mut().ok().and_then(|mut m| if on { None } else { m.take() }));
    if let Some(m) = old { unsafe { KillTimer(m.hwnd, 1); DestroyWindow(m.hwnd); } }
    if !on || MINI.with(|m| m.try_borrow().map_or(true, |m| m.is_some())) { return; }
    unsafe {
        let (class, inst) = (wide("NetWatchMini"), GetModuleHandleW(null()));
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.style = CS_DBLCLKS;
        wc.lpfnWndProc = Some(proc);
        (wc.hInstance, wc.lpszClassName, wc.hCursor) = (inst, class.as_ptr(), LoadCursorW(null_mut(), IDC_ARROW));
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED, class.as_ptr(), wide("NetWatch 小視窗").as_ptr(), WS_POPUP, opt.at.map_or(0, |a| a.0), opt.at.map_or(0, |a| a.1), 10, 10, null_mut(), null_mut(), inst, null());
        if hwnd.is_null() { crate::log!("無法建立小視窗"); OPEN.store(false, SeqCst); engine.set_mini(false); return; }
        let m = Mini { hwnd, engine: engine.clone(), ask, opt, now: Glance::default(), count: None, rate: None, icon: (String::new(), 0, null_mut()), fonts: (0, [null_mut(); 4]) };
        MINI.with(|x| *x.borrow_mut() = Some(m));
        update(true);
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(hwnd, 1, 2000, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn regions() {
        let l = |bad: &str| ["tw", "jp", "kr", "us", "eu"].iter().map(|i| (i.to_string(), i.to_string(), *i == "tw", if *i == bad { "down" } else { "ok" }, Some(1.0))).collect::<Vec<_>>();
        assert_eq!(pick(&l(""), false), [0, 1, 3]);
        assert_eq!(pick(&l("eu"), false), [0, 1, 4]);
        assert_eq!(pick(&l(""), true).len(), 5);
        assert!(pick(&[], false).is_empty());
    }
    #[test]
    fn edges() {
        let work = RECT { left: 0, top: 0, right: 1000, bottom: 800 };
        let mut r = RECT { left: 8, top: 705, right: 108, bottom: 795 };
        snap(&mut r, &work, 14);
        assert_eq!((r.left, r.top, r.right, r.bottom), (0, 710, 100, 800));
        assert_eq!(inside(1900, -50, 250, 120, &work), (750, 0));
        assert_eq!((size(0.0), size(1500.0), size(123_456_789.0)), ("0 B/秒".into(), "1.5 KB/秒".into(), "123 MB/秒".into()));
    }
}
