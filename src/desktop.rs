//! 視窗、系統匣與 Windows 通知
use crate::db::Db;
use crate::engine::{Desk, Engine, Note};
use crate::{log, mini, selfup, serve, wall, App};
use std::ptr::{null, null_mut};
use std::path::Path;
use std::sync::OnceLock;
use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Fullscreen, Icon, Theme, Window, WindowBuilder};
use windows::core::{HSTRING, PCWSTR};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject, INFINITE};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder};

enum Ev { Note(Note), Show, Folder, Quit, TaskbarCreated, Mini(bool), Full(bool), Wall(bool), WallTick, Check, Checked(Option<String>), Update }
static PROXY: OnceLock<EventLoopProxy<Ev>> = OnceLock::new();
static SHOW: OnceLock<usize> = OnceLock::new();
fn send(e: Ev) { if let Some(p) = PROXY.get() { let _ = p.send_event(e); } }
pub fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

pub fn message(s: &str) { unsafe { MessageBoxW(null_mut(), wide(s).as_ptr(), wide("NetWatch 一纜無遺").as_ptr(), MB_ICONERROR | MB_OK); } }
fn open(target: &str) { unsafe { ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(target).as_ptr(), null(), null(), SW_SHOWNORMAL); } }
/// 重複執行時，通知既有的執行個體把視窗叫出來
pub fn first_instance() -> bool {
    let test = if std::env::var_os("NETWATCH_HOME").is_some() { ".Custom" } else { "" }; // 指定其他資料夾時可同時執行
    unsafe {
        let h = CreateEventW(null(), 0, 0, wide(&format!("Local\\NetWatch.Show{test}")).as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS { AllowSetForegroundWindow(ASFW_ANY); SetEvent(h); return false; }
        let _ = SHOW.set(h as usize);
        true
    }
}

// ---------- 通知 ----------
const APP_ID: &str = "NetWatch.App";
/// 通知要顯示名稱與圖示，必須先在目前使用者的登錄檔登記
fn register_toast(data: &Path) -> Result<(), String> {
    let icon = data.join("notify.png");
    std::fs::write(&icon, include_bytes!("../desktop/netwatch.png")).map_err(|e| e.to_string())?;
    let key = wide(&format!("Software\\Classes\\AppUserModelId\\{APP_ID}"));
    for (k, v) in [("DisplayName", "NetWatch 一纜無遺".to_string()), ("IconUri", icon.to_string_lossy().into_owned())] {
        let v = wide(&v);
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(wide(k).as_ptr()), REG_SZ.0, Some(v.as_ptr() as _), (v.len() * 2) as u32) }.ok().map_err(|e| e.to_string())?;
    }
    Ok(())
}
fn escape(s: &str) -> String { s.chars().filter(|c| !c.is_control()).map(|c| match c { '&' => "&amp;".into(), '<' => "&lt;".into(), '>' => "&gt;".into(), '"' => "&quot;".into(), c => c.to_string() }).collect() }
/// 不經過工作列，因此替換過工作列的電腦也能顯示
fn toast(title: &str, text: &str) -> windows::core::Result<ToastNotification> {
    let x = XmlDocument::new()?;
    x.LoadXml(&HSTRING::from(format!("<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>", escape(title), escape(text))))?;
    let t = ToastNotification::CreateToastNotification(&x)?;
    t.Activated(&TypedEventHandler::new(|_, _| { send(Ev::Show); Ok(()) }))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&t)?;
    Ok(t)
}

// ---------- 系統匣 ----------
const WM_TRAY: u32 = WM_APP + 1;
struct Tray { hwnd: HWND, icon: HICON, level: String, title: String, toasts: bool, shown: Option<ToastNotification> }
unsafe extern "system" fn tray_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    static TASKBAR: OnceLock<u32> = OnceLock::new();
    unsafe {
        if msg == *TASKBAR.get_or_init(|| RegisterWindowMessageW(wide("TaskbarCreated").as_ptr())) { send(Ev::TaskbarCreated); return 0; }
        if msg == WM_TRAY {
            match l as u32 { WM_LBUTTONUP | NIN_BALLOONUSERCLICK => send(Ev::Show), WM_RBUTTONUP => menu(h), _ => {} }
            return 0;
        }
        DefWindowProcW(h, msg, w, l)
    }
}
static TITLE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
/// 有新版本時的版本號
static NEW: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
unsafe fn menu(h: HWND) {
    unsafe {
        let (m, mut p) = (CreatePopupMenu(), POINT { x: 0, y: 0 });
        let add = |f, id, s: &str| { AppendMenuW(m, f, id, wide(s).as_ptr()); };
        add(MF_GRAYED, 0, concat!("NetWatch 一纜無遺 v", env!("CARGO_PKG_VERSION")));
        add(MF_GRAYED, 0, &crate::util::lock(&TITLE).replace('&', "&&"));
        add(MF_SEPARATOR, 0, "");
        add(MF_STRING, 1, "開啟 NetWatch");
        let open = mini::OPEN.load(std::sync::atomic::Ordering::SeqCst);
        add(if open { MF_CHECKED } else { MF_STRING }, 4, "桌面小視窗");
        add(if wall::on() { MF_CHECKED } else { MF_STRING }, 6, "動態桌布");
        add(MF_STRING, 2, "開啟資料夾");
        let new = crate::util::lock(&NEW).clone();
        add(MF_STRING, 5, &new.as_ref().map_or("檢查更新".into(), |v| format!("更新到 {v} 並重新啟動")));
        add(MF_STRING, 3, "結束監測");
        SetMenuDefaultItem(m, 1, 0);
        GetCursorPos(&mut p);
        SetForegroundWindow(h); // 否則點選單外面時不會關閉
        let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, 0, h, null());
        PostMessageW(h, WM_NULL, 0, 0);
        DestroyMenu(m);
        match c { 1 => send(Ev::Show), 2 => send(Ev::Folder), 3 => send(Ev::Quit), 4 => send(Ev::Mini(!open)), 6 => send(Ev::Wall(!wall::on())), 5 => send(if new.is_some() { Ev::Update } else { Ev::Check }), _ => {} }
    }
}
/// 依狀態畫出圓形圖示
fn tray_icon(level: &str) -> HICON { level_icon(level, unsafe { GetSystemMetrics(SM_CXSMICON) }) }
pub fn level_icon(level: &str, n: i32) -> HICON {
    let n = n.clamp(16, 64);
    let c: [f32; 3] = match level { "good" => [53., 208., 127.], "warning" => [251., 179., 21.], "serious" => [241., 138., 89.], "critical" => [255., 85., 88.], _ => [138., 163., 179.] };
    let (r, dark) = (n as f32 / 2.0, [7f32, 24., 39.]);
    let mut px = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n { for x in 0..n {
        let d = ((x as f32 + 0.5 - r).powi(2) + (y as f32 + 0.5 - r).powi(2)).sqrt();
        let cover = |edge: f32| (edge - d + 0.5).clamp(0.0, 1.0);
        let (alpha, inner, dot) = (cover(r - 0.5), cover(r * 0.8), cover(r * 0.42));
        let ring = (1.0 - inner).max(dot);
        for i in [2, 1, 0] { px.push((dark[i] + (c[i] - dark[i]) * ring) as u8); }
        px.push((alpha * 255.0) as u8);
    } }
    unsafe {
        let (color, mask) = (CreateBitmap(n, n, 1, 32, px.as_ptr() as _), CreateBitmap(n, n, 1, 1, null()));
        let h = CreateIconIndirect(&ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color });
        DeleteObject(color as _);
        DeleteObject(mask as _);
        h
    }
}
fn put(dst: &mut [u16], s: &str) {
    // 不可切斷代理對，最後保留結尾的 0
    let mut n = 0;
    for c in s.chars() { let k = c.len_utf16(); if n + k >= dst.len() { break; } c.encode_utf16(&mut dst[n..]); n += k; }
    dst[n] = 0;
}
impl Tray {
    fn new(data: &Path) -> Tray {
        let toasts = register_toast(data).map_err(|e| log!("無法登記通知，改用傳統通知：{e}")).is_ok();
        unsafe {
            let (class, inst) = (wide("NetWatchTray"), GetModuleHandleW(null()));
            let mut wc: WNDCLASSW = std::mem::zeroed();
            wc.lpfnWndProc = Some(tray_proc);
            (wc.hInstance, wc.lpszClassName) = (inst, class.as_ptr());
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, null_mut(), null_mut(), inst, null());
            let t = Tray { hwnd, icon: tray_icon("learning"), level: "learning".into(), title: "啟動中".into(), toasts, shown: None };
            t.add();
            t
        }
    }
    fn data(&self, flags: NOTIFY_ICON_DATA_FLAGS) -> NOTIFYICONDATAW {
        let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        (d.cbSize, d.hWnd, d.uID, d.uFlags, d.uCallbackMessage, d.hIcon) = (size_of::<NOTIFYICONDATAW>() as u32, self.hwnd, 1, flags, WM_TRAY, self.icon);
        put(&mut d.szTip, &format!("NetWatch：{}", self.title));
        d
    }
    fn add(&self) { *crate::util::lock(&TITLE) = self.title.clone(); unsafe { Shell_NotifyIconW(NIM_ADD, &self.data(NIF_ICON | NIF_MESSAGE | NIF_TIP)); } }
    fn status(&mut self, level: String, title: String) {
        if self.level == level && self.title == title { return; }
        let old = if self.level != level { std::mem::replace(&mut self.icon, tray_icon(&level)) } else { null_mut() };
        (self.level, self.title) = (level, title);
        *crate::util::lock(&TITLE) = self.title.clone();
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.data(NIF_ICON | NIF_TIP)); if !old.is_null() { DestroyIcon(old); } }
    }
    fn notify(&mut self, title: &str, text: &str, level: &str) {
        if self.toasts {
            // 保留物件，點選通知時才收得到
            match toast(title, text) { Ok(t) => { self.shown = Some(t); return; } Err(e) => log!("通知無法送出，改用傳統通知：{e}") }
        }
        let mut d = self.data(NIF_INFO);
        put(&mut d.szInfoTitle, title);
        put(&mut d.szInfo, if text.is_empty() { " " } else { text }); // 內容為空時 Windows 不顯示
        d.dwInfoFlags = match level { "critical" => NIIF_ERROR, "good" => NIIF_INFO, _ => NIIF_WARNING };
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &d); }
    }
}
impl Drop for Tray { fn drop(&mut self) { unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data(0)); DestroyIcon(self.icon); } } }

// ---------- 視窗 ----------
type Place = (i32, i32, u32, u32, bool); // 位置、大小、是否最大化
struct View { web: WebView, win: Window }
fn create(t: &EventLoopWindowTarget<Ev>, ctx: &mut WebContext, url: &str, at: Option<Place>) -> Result<View, String> {
    let mut b = WindowBuilder::new().with_title("NetWatch 一纜無遺").with_theme(Some(Theme::Dark)).with_background_color((4, 10, 18, 255)).with_min_inner_size(LogicalSize::new(380.0, 480.0)).with_window_icon(Icon::from_resource(1, None).ok());
    // 螢幕可能已經更換，只還原仍看得到的位置
    let seen = at.filter(|a| a.2 > 0 && t.available_monitors().any(|m| { let (p, s) = (m.position(), m.size()); let (x, y) = (a.0 + a.2 as i32 / 2, a.1 + 20); x >= p.x && x < p.x + s.width as i32 && y >= p.y && y < p.y + s.height as i32 }));
    b = match seen { Some(a) => b.with_position(PhysicalPosition::new(a.0, a.1)).with_inner_size(PhysicalSize::new(a.2, a.3)), None => {
        // 不超過螢幕可用範圍，保留工作列與標題列的空間
        let (w, h) = t.primary_monitor().map_or((1440.0, 900.0), |m| { let s = m.size().to_logical::<f64>(m.scale_factor()); (s.width * 0.92, s.height * 0.86) });
        b.with_inner_size(LogicalSize::new(w.min(1440.0), h.min(900.0)))
    } };
    let win = b.with_maximized(at.is_some_and(|a| a.4)).build(t).map_err(|e| e.to_string())?;
    // 遠端桌面會讓系統回報「減少動畫」，不代表使用者的選擇；畫面上仍可手動關閉
    let remote = unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0;
    let base = url.to_string();
    let external = |u: &str| if u.starts_with("https://") || u.starts_with("http://") { open(u) };
    let web = WebViewBuilder::new_with_web_context(ctx).with_background_color((4, 10, 18, 255)).with_url(url)
        .with_initialization_script(if remote { "try{localStorage.getItem('motion')||localStorage.setItem('motion','on')}catch{}" } else { "" })
        .with_navigation_handler(move |u| { let own = u.starts_with(&base); if !own { external(&u); } own })
        .with_new_window_req_handler(move |u, _| { external(&u); NewWindowResponse::Deny })
        .build(&win).map_err(|e| e.to_string())?;
    Ok(View { web, win })
}

/// 動態桌布：與主畫面共用設定，另開一個不能操作的視窗
struct Wall { web: WebView, win: Window, spot: wall::Spot, seen: bool }
fn paper(t: &EventLoopWindowTarget<Ev>, ctx: &mut WebContext, url: &str) -> Result<Wall, String> {
    let s = wall::screen();
    let win = WindowBuilder::new().with_title("NetWatch 動態桌布").with_decorations(false).with_resizable(false).with_focused(false).with_visible(false).with_skip_taskbar(true).with_background_color((2, 4, 12, 255))
        .with_position(PhysicalPosition::new(s.left, s.top)).with_inner_size(PhysicalSize::new((s.right - s.left) as u32, (s.bottom - s.top) as u32)).build(t).map_err(|e| e.to_string())?;
    let web = WebViewBuilder::new_with_web_context(ctx).with_background_color((2, 4, 12, 255)).with_url(format!("{url}?wall#overview")).with_focused(false)
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny).build(&win).map_err(|e| e.to_string())?;
    let spot = wall::attach(win.hwnd() as _);
    log!("動態桌布已開啟：{spot:?}");
    Ok(Wall { web, win, spot, seen: true })
}

pub fn run(app: App, db: Db) -> Result<(), String> {
    let el = EventLoopBuilder::<Ev>::with_user_event().build();
    let _ = PROXY.set(el.create_proxy());
    let engine = Engine::new(app.cfg, db, |n| send(Ev::Note(n)));
    engine.start();
    let url = format!("http://127.0.0.1:{}/", serve::serve(engine.clone(), true)?);
    log!("NetWatch v{} 執行中：{url}", env!("CARGO_PKG_VERSION"));
    if let Some(h) = SHOW.get().copied() { std::thread::spawn(move || loop { if unsafe { WaitForSingleObject(h as _, INFINITE) } != 0 { return; } send(Ev::Show); }); }

    engine.offer(Desk { mini: |on| send(Ev::Mini(on)), full: |on| send(Ev::Full(on)), wall: |on| send(Ev::Wall(on)), update: || send(Ev::Update), progress: selfup::view });
    let ask: fn(mini::Ask) = |a| send(match a { mini::Ask::Main => Ev::Show, mini::Ask::Close => Ev::Mini(false) });
    if engine.db.get::<mini::Options>("mini").is_some_and(|x| x.0.on) { send(Ev::Mini(true)); }
    *crate::util::lock(&NEW) = engine.new_version();
    let mut tray = Some(Tray::new(&app.home.join("data")));
    if let Some(t) = &mut tray {
        if std::env::args().any(|a| a == "--updated") { t.notify(concat!("已更新到 ", env!("CARGO_PKG_VERSION")), "紀錄與設定都已保留。", "good"); }
        if std::env::args().any(|a| a == "--reverted") { t.notify("更新沒有成功", concat!("新版無法正常啟動，已換回 ", env!("CARGO_PKG_VERSION"), "，紀錄與設定不受影響。"), "warning"); }
    }
    let mut ctx = WebContext::new(Some(app.home.join("data").join("webview")));
    let mut view: Option<View> = None;
    let mut sheet: Option<Wall> = None;
    if engine.db.get::<bool>("wall").is_some_and(|x| x.0) { send(Ev::Wall(true)); }
    std::thread::spawn(|| loop { std::thread::sleep(std::time::Duration::from_secs(1)); if wall::on() { send(Ev::WallTick); } });
    el.run(move |ev, t, cf| {
        *cf = ControlFlow::Wait;
        match ev {
            ref ev @ (Event::NewEvents(StartCause::Init) | Event::UserEvent(Ev::Show)) => {
                if let Some(v) = &view { v.win.set_minimized(false); v.win.set_focus(); let _ = v.web.focus(); return; }
                match create(t, &mut ctx, &url, engine.db.get::<Place>("window").map(|x| x.0)) {
                    Ok(v) => { v.win.set_focus(); view = Some(v); }
                    Err(e) => { log!("無法建立視窗，改用瀏覽器：{e}"); open(&url); }
                }
                if matches!(ev, Event::NewEvents(_)) { selfup::confirm(); }
            }
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } if sheet.as_ref().is_some_and(|w| w.win.id() == window_id) => {}
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                if let Some(v) = view.take() { remember(&engine, &v.win); }
                if engine.db.get::<bool>("toldBackground").is_none() {
                    engine.db.set("toldBackground", &true);
                    if let Some(t) = &mut tray { t.notify("NetWatch 仍在背景監測", "點系統匣圖示可再次開啟，按右鍵可開啟桌面小視窗；要完全停止請選「結束監測」。", "good"); }
                }
            }
            Event::UserEvent(Ev::Note(Note::Status { level, title })) => if let Some(t) = &mut tray { t.status(level, title); },
            Event::UserEvent(Ev::Note(Note::Event { level, title, detail })) => if let Some(t) = &mut tray { t.notify(&title, &detail, &level); },
            Event::UserEvent(Ev::Note(Note::Update { title, detail })) => { *crate::util::lock(&NEW) = engine.new_version(); if let Some(t) = &mut tray { t.notify(&title, &detail, "good"); } }
            // 開啟主畫面以顯示進度
            Event::UserEvent(Ev::Update) => if let Some(v) = engine.new_version() { selfup::start(v, || send(Ev::Quit)); send(Ev::Show); },
            // 查詢可能要幾秒，不可卡住視窗
            Event::UserEvent(Ev::Check) => { let e = engine.clone(); std::thread::spawn(move || send(Ev::Checked(e.check_update()))); }
            Event::UserEvent(Ev::Checked(err)) => {
                let new = engine.new_version();
                *crate::util::lock(&NEW) = new.clone();
                if let Some(t) = &mut tray { match (err, new) {
                    (Some(e), _) => t.notify("無法檢查更新", &format!("{e}。請稍後再試。"), "warning"),
                    (_, Some(v)) => t.notify(&format!("NetWatch 有新版本 {v}"), "點這則通知開啟 NetWatch，再按右上方的更新。", "good"),
                    _ => t.notify("已是最新版本", concat!("目前是 ", env!("CARGO_PKG_VERSION"), "。"), "good"),
                } }
            }
            Event::UserEvent(Ev::TaskbarCreated) => { if let Some(t) = &tray { t.add(); } if wall::on() { sheet = None; send(Ev::Wall(true)); } } // 桌面重新啟動後，原本的底層視窗已不存在
            Event::UserEvent(Ev::Mini(on)) => mini::set(&engine, on, ask),
            Event::UserEvent(Ev::Full(on)) => if let Some(v) = &view { v.win.set_fullscreen(on.then_some(Fullscreen::Borderless(None))); let _ = v.web.focus(); },
            Event::UserEvent(Ev::Wall(on)) => {
                sheet = None;
                if on { match paper(t, &mut ctx, &url) { Ok(w) => sheet = Some(w), Err(e) => { log!("無法開啟動態桌布：{e}"); if let Some(t) = &mut tray { t.notify("無法開啟動態桌布", &e, "warning"); } } } }
                wall::ON.store(sheet.is_some(), std::sync::atomic::Ordering::SeqCst);
                engine.db.set("wall", &sheet.is_some());
            }
            Event::UserEvent(Ev::WallTick) => if let Some(w) = &mut sheet {
                let h = w.win.hwnd() as HWND;
                wall::keep(h, w.spot);
                let see = !wall::covered(h);
                if see != w.seen { w.seen = see; let _ = w.web.set_visible(see); }
            },
            Event::UserEvent(Ev::Folder) => open(&app.home.to_string_lossy()),
            Event::UserEvent(Ev::Quit) => {
                if let Some(v) = view.take() { remember(&engine, &v.win); }
                sheet = None;
                tray = None;
                engine.save();
                *cf = ControlFlow::Exit;
            }
            _ => {}
        }
    })
}
fn remember(e: &Engine, w: &Window) {
    if w.is_minimized() || w.fullscreen().is_some() { return; }
    let old = e.db.get::<Place>("window").map(|x| x.0);
    let place = if w.is_maximized() { old.map(|o| (o.0, o.1, o.2, o.3, true)).unwrap_or((0, 0, 0, 0, true)) } else { let (Ok(p), s) = (w.outer_position(), w.inner_size()) else { return }; (p.x, p.y, s.width, s.height, false) };
    e.db.set("window", &place);
}
