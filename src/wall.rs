//! 動態桌布：把展示畫面放在桌面圖示後面。Explorer 的桌面用系統提供的底層視窗；
//! 其他桌面程式把圖示和底圖畫在同一層，改為半透明疊在上面，滑鼠會穿透
use crate::desktop::wide;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub static ON: AtomicBool = AtomicBool::new(false);
pub fn on() -> bool { ON.load(SeqCst) }

/// 放在哪裡：桌面圖示後面，或疊在桌面上（附桌面視窗，用來維持上下順序）
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spot { Behind, Over(usize) }

fn find(parent: HWND, class: &str) -> HWND { unsafe { FindWindowExW(parent, null_mut(), wide(class).as_ptr(), null()) } }
fn explorer(h: HWND) -> bool {
    unsafe {
        let mut pid = 0; GetWindowThreadProcessId(h, &mut pid);
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid); if p.is_null() { return false; }
        let (mut b, mut n) = ([0u16; 600], 600u32);
        let ok = QueryFullProcessImageNameW(p, 0, b.as_mut_ptr(), &mut n) != 0; CloseHandle(p);
        ok && String::from_utf16_lossy(&b[..n as usize]).to_lowercase().ends_with("\\explorer.exe")
    }
}
/// 圖示所在的頂層視窗後面那一個 WorkerW
unsafe extern "system" fn seek(h: HWND, out: LPARAM) -> i32 {
    if find(h, "SHELLDLL_DefView").is_null() { return 1; }
    let w = unsafe { FindWindowExW(null_mut(), h, wide("WorkerW").as_ptr(), null()) };
    if w.is_null() { return 1; }
    unsafe { *(out as *mut HWND) = w }; 0
}
pub fn screen() -> RECT {
    unsafe {
        let mut i: MONITORINFO = std::mem::zeroed(); i.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY), &mut i); i.rcMonitor
    }
}
/// 放上桌面；h 為剛建立、尚未顯示的視窗
pub fn attach(h: HWND) -> Spot {
    unsafe {
        let r = screen(); let (w, t) = (r.right - r.left, r.bottom - r.top);
        let desk = find(null_mut(), "Progman");
        if !desk.is_null() && explorer(desk) {
            let mut res = 0;
            SendMessageTimeoutW(desk, 0x052C, 0xD, 1, SMTO_NORMAL, 1000, &mut res); // 請 Explorer 建立底層視窗
            let icons = find(desk, "SHELLDLL_DefView");
            // 24H2 起圖示與底圖都是 Progman 的子視窗，桌布要夾在兩者之間
            let nested = !icons.is_null() && !find(desk, "WorkerW").is_null();
            let mut worker: HWND = null_mut();
            if !nested { EnumWindows(Some(seek), &mut worker as *mut HWND as LPARAM); }
            let parent = if nested { desk } else { worker };
            if !parent.is_null() {
                SetWindowLongPtrW(h, GWL_STYLE, (GetWindowLongPtrW(h, GWL_STYLE) as u32 & !WS_POPUP | WS_CHILD) as isize);
                if nested { SetWindowLongPtrW(h, GWL_EXSTYLE, GetWindowLongPtrW(h, GWL_EXSTYLE) | WS_EX_LAYERED as isize); SetLayeredWindowAttributes(h, 0, 255, LWA_ALPHA); }
                if !SetParent(h, parent).is_null() {
                    let mut p = POINT { x: r.left, y: r.top }; windows_sys::Win32::Graphics::Gdi::ScreenToClient(parent, &mut p);
                    SetWindowPos(h, if nested { icons } else { HWND_TOP }, p.x, p.y, w, t, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED);
                    return Spot::Behind;
                }
            }
        }
        let ex = (WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as isize;
        SetWindowLongPtrW(h, GWL_EXSTYLE, GetWindowLongPtrW(h, GWL_EXSTYLE) & !(WS_EX_APPWINDOW as isize) | ex);
        SetLayeredWindowAttributes(h, 0, 215, LWA_ALPHA);
        SetWindowPos(h, HWND_BOTTOM, r.left, r.top, w, t, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED);
        let s = Spot::Over(desk as usize); keep(h, s); s
    }
}
/// 桌面被點選後會移到上層，重新放回緊貼桌面上方的位置
pub fn keep(h: HWND, s: Spot) {
    let Spot::Over(d) = s else { return };
    let d = d as HWND;
    unsafe {
        if d.is_null() || IsWindow(d) == 0 || GetWindow(d, GW_HWNDPREV) == h { return; }
        let above = GetWindow(d, GW_HWNDPREV);
        SetWindowPos(h, if above.is_null() { HWND_TOP } else { above }, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
    }
}
/// 由上往下找，直到桌布或桌面為止；有視窗把整個螢幕蓋住就記為 true
unsafe extern "system" fn above(h: HWND, out: LPARAM) -> i32 {
    let (me, full) = unsafe { &mut *(out as *mut (HWND, bool)) };
    if h == *me { return 0; }
    unsafe {
        if IsWindowVisible(h) == 0 || IsIconic(h) != 0 || GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT != 0 { return 1; }
        let mut c = [0u16; 40]; let n = GetClassNameW(h, c.as_mut_ptr(), 40).max(0) as usize;
        if matches!(String::from_utf16_lossy(&c[..n]).as_str(), "Progman" | "WorkerW") { return 1; }
        let mut cloaked = 0u32; // 其他虛擬桌面的視窗仍算「可見」，要另外排除
        DwmGetWindowAttribute(h, DWMWA_CLOAKED as u32, &mut cloaked as *mut u32 as _, 4);
        if cloaked != 0 { return 1; }
        let (mut a, s) = (RECT { left: 0, top: 0, right: 0, bottom: 0 }, screen());
        GetWindowRect(h, &mut a);
        *full = if IsZoomed(h) != 0 { a.left < s.right && a.right > s.left && a.top < s.bottom && a.bottom > s.top } else { a.left <= s.left && a.top <= s.top && a.right >= s.right && a.bottom >= s.bottom };
        !*full as i32
    }
}
/// 被其他視窗整個蓋住時看不到桌布，應暫停繪製
pub fn covered(h: HWND) -> bool {
    let mut q = (h, false);
    unsafe { EnumWindows(Some(above), &mut q as *mut (HWND, bool) as LPARAM); }
    q.1
}
