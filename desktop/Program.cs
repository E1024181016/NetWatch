using System.Diagnostics;
using System.Drawing.Drawing2D;
using System.IO.Compression;
using System.Runtime.InteropServices;
using System.Text.Json;

namespace NetWatchApp;

static class Program
{
    [STAThread]
    static void Main()
    {
        // 重複執行時，通知既有的執行個體把視窗叫出來
        using var show = new EventWaitHandle(false, EventResetMode.AutoReset, @"Local\NetWatch.Show", out bool first);
        if (!first) { show.Set(); return; }
        ApplicationConfiguration.Initialize();
        string root, home;
        try { (root, home) = Files.Locate(); }
        catch (Exception e) { MessageBox.Show($"無法準備程式檔案：{e.Message}", "NetWatch", MessageBoxButtons.OK, MessageBoxIcon.Error); return; }
        Application.Run(new Tray(show, root, home));
    }
}

/// <summary>root 是程式檔，home 是設定與監測資料。資料夾版兩者相同；單一 EXE 版展開到 %LOCALAPPDATA%\NetWatch。</summary>
static class Files
{
    public static (string Root, string Home) Locate()
    {
        string here = AppContext.BaseDirectory;
        using var payload = typeof(Files).Assembly.GetManifestResourceStream("payload.zip");
        if (payload is null) return (here, here);
        string home = Environment.GetEnvironmentVariable("NETWATCH_HOME") is { Length: > 0 } h ? Path.GetFullPath(h)
            : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "NetWatch");
        string apps = Path.Combine(home, "app"), root = Path.Combine(apps, $"{Application.ProductVersion}-{typeof(Files).Module.ModuleVersionId.ToString("N")[..8]}");
        if (!Directory.Exists(root))
        {
            // 先展開到暫存名稱再改名，中途中斷也不會留下不完整的程式
            string tmp = Path.Combine(apps, $"tmp-{Environment.ProcessId}");
            if (Directory.Exists(tmp)) Directory.Delete(tmp, true);
            Directory.CreateDirectory(tmp);
            using (var zip = new ZipArchive(payload)) zip.ExtractToDirectory(tmp);
            Directory.Move(tmp, root);
        }
        foreach (var old in Directory.GetDirectories(apps)) if (old != root) try { Directory.Delete(old, true); } catch (Exception e) when (e is IOException or UnauthorizedAccessException) { }
        return (root, home);
    }
}

sealed class Tray : ApplicationContext
{
    readonly string root, home;
    readonly string url;
    readonly HttpClient http = new() { Timeout = TimeSpan.FromSeconds(4) };
    readonly NotifyIcon icon = new();
    readonly ToolStripMenuItem status = new("啟動中") { Enabled = false };
    readonly System.Windows.Forms.Timer timer = new() { Interval = 10_000 };
    readonly Control ui = new();
    readonly RegisteredWaitHandle wait;
    Process? server, window;
    StreamWriter? log;
    string lastError = "", level = "";
    long lastEvent = -1;
    int crashes;
    bool quitting, polling, toldBackground;

    public Tray(EventWaitHandle show, string root, string home)
    {
        (this.root, this.home) = (root, home);
        int port = 8787;
        try
        {
            foreach (var f in new[] { Path.Combine(root, "config.json"), Path.Combine(home, "config.local.json") })
            {
                if (f.EndsWith(".local.json") && !File.Exists(f)) continue;
                using var cfg = JsonDocument.Parse(File.ReadAllText(f));
                if (cfg.RootElement.TryGetProperty("port", out var p)) port = p.GetInt32();
            }
        }
        catch (Exception e) { Fail($"無法讀取設定檔：{e.Message}"); }
        url = $"http://127.0.0.1:{port}/";
        ui.CreateControl(); _ = ui.Handle;

        var menu = new ContextMenuStrip();
        menu.Items.Add(new ToolStripMenuItem($"NetWatch v{Application.ProductVersion}") { Enabled = false });
        menu.Items.Add(status);
        menu.Items.Add(new ToolStripSeparator());
        menu.Items.Add("開啟 NetWatch", null, (_, _) => OpenWindow());
        menu.Items.Add("開啟資料夾", null, (_, _) => Process.Start(new ProcessStartInfo(this.home) { UseShellExecute = true })?.Dispose());
        menu.Items.Add("結束監測", null, (_, _) => Quit());
        icon.ContextMenuStrip = menu;
        icon.MouseClick += (_, e) => { if (e.Button == MouseButtons.Left) OpenWindow(); };
        icon.BalloonTipClicked += (_, _) => OpenWindow();
        SetLevel("learning", "NetWatch 啟動中");
        icon.Visible = true;

        wait = ThreadPool.RegisterWaitForSingleObject(show, (_, _) => ui.BeginInvoke(OpenWindow), null, -1, false);
        timer.Tick += async (_, _) => await Poll();
        _ = Start();
    }

    async Task Start()
    {
        if (!await Alive())
        {
            StartServer();
            for (int i = 0; i < 60 && !quitting && !await Alive(); i++) await Task.Delay(250);
        }
        if (quitting) return;
        if (!await Alive()) { Fail($"監測服務沒有啟動。\n{lastError}"); return; }
        OpenWindow();
        timer.Start();
        await Poll();
    }

    // 必須確認回應的是 NetWatch，而不是碰巧使用同一個連接埠的其他程式
    async Task<bool> Alive()
    {
        try
        {
            using var d = JsonDocument.Parse(await http.GetStringAsync(url + "api/state"));
            return d.RootElement.TryGetProperty("interval", out _);
        }
        catch { return false; }
    }

    void StartServer()
    {
        Directory.CreateDirectory(Path.Combine(home, "data"));
        log?.Dispose();
        log = new StreamWriter(new FileStream(Path.Combine(home, "data", "netwatch.log"), FileMode.Create, FileAccess.Write, FileShare.ReadWrite)) { AutoFlush = true };
        var writer = log;
        string bundled = Path.Combine(root, "runtime", "node.exe");
        var info = new ProcessStartInfo(File.Exists(bundled) ? bundled : "node.exe")
        {
            WorkingDirectory = root, UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardInput = true, RedirectStandardOutput = true, RedirectStandardError = true,
            StandardOutputEncoding = System.Text.Encoding.UTF8, StandardErrorEncoding = System.Text.Encoding.UTF8,
        };
        info.ArgumentList.Add("server.mjs");
        info.Environment["NETWATCH_HOME"] = home;
        info.Environment["NETWATCH_PARENT"] = "1"; // 本程式結束時 stdin 關閉，服務會跟著結束，不留孤兒程序
        void Write(string? s, bool err) { if (s is null) return; if (err) lastError = s; try { lock (writer) writer.WriteLine(s); } catch (ObjectDisposedException) { } }
        try
        {
            var p = new Process { StartInfo = info, EnableRaisingEvents = true };
            p.OutputDataReceived += (_, e) => Write(e.Data, false);
            p.ErrorDataReceived += (_, e) => Write(e.Data, true);
            p.Exited += (_, _) => ui.BeginInvoke(() => ServerExited(p));
            p.Start(); p.BeginOutputReadLine(); p.BeginErrorReadLine();
            server = p;
        }
        catch (Exception e) { lastError = $"找不到 Node.js：{e.Message}"; }
    }

    async void ServerExited(Process p)
    {
        if (quitting || p != server || !timer.Enabled) return;
        SetLevel("critical", "監測服務意外停止，正在重新啟動");
        if (++crashes > 3) { Fail($"監測服務連續停止。\n{lastError}\n\n記錄檔：{Path.Combine(home, "data", "netwatch.log")}"); return; }
        await Task.Delay(3000);
        if (!quitting) StartServer();
    }

    async Task Poll()
    {
        if (polling || quitting) return;
        polling = true;
        try
        {
            using var d = JsonDocument.Parse(await http.GetStringAsync(url + "api/state"));
            var r = d.RootElement;
            if (r.TryGetProperty("verdict", out var v)) SetLevel(v.GetProperty("level").GetString()!, v.GetProperty("title").GetString()!);
            long max = 0;
            JsonElement? newest = null;
            foreach (var e in r.GetProperty("events").EnumerateArray()) { long id = e.GetProperty("id").GetInt64(); if (id > max) { max = id; newest = e; } }
            if (lastEvent >= 0 && max > lastEvent && newest is { } n)
            {
                string lv = n.GetProperty("level").GetString()!, detail = n.GetProperty("detail").GetString() ?? "";
                icon.ShowBalloonTip(8000, n.GetProperty("title").GetString()!, detail.Length == 0 ? " " : detail, lv == "critical" ? ToolTipIcon.Error : lv == "good" ? ToolTipIcon.Info : ToolTipIcon.Warning);
            }
            lastEvent = max;
        }
        catch when (!quitting) { SetLevel("critical", "無法連到監測服務"); }
        finally { polling = false; }

        if (window is { HasExited: true })
        {
            window.Dispose(); window = null;
            if (!toldBackground) { toldBackground = true; icon.ShowBalloonTip(6000, "NetWatch 仍在背景監測", "點系統匣圖示可再次開啟；要完全停止請按右鍵選「結束監測」。", ToolTipIcon.Info); }
        }
    }

    void OpenWindow()
    {
        if (quitting) return;
        if (window is { HasExited: false })
        {
            window.Refresh();
            if (window.MainWindowHandle != 0) { if (IsIconic(window.MainWindowHandle)) ShowWindow(window.MainWindowHandle, 9); SetForegroundWindow(window.MainWindowHandle); return; }
        }
        string? edge = new[] { Environment.SpecialFolder.ProgramFilesX86, Environment.SpecialFolder.ProgramFiles }
            .Select(f => Path.Combine(Environment.GetFolderPath(f), @"Microsoft\Edge\Application\msedge.exe")).FirstOrDefault(File.Exists);
        try
        {
            if (edge is null) { Process.Start(new ProcessStartInfo(url) { UseShellExecute = true }); return; }
            var info = new ProcessStartInfo(edge) { UseShellExecute = false };
            // 獨立設定檔：不碰使用者平常的 Edge 資料，也讓視窗有自己的程序可追蹤
            string profile = Path.Combine(home, "data", "window");
            foreach (var a in new[] { $"--app={url}", $"--user-data-dir={profile}", "--no-first-run", "--no-default-browser-check", "--disable-background-mode", "--disable-extensions", "--disable-sync", "--force-dark-mode" }) info.ArgumentList.Add(a);
            if (!Directory.Exists(profile)) info.ArgumentList.Add("--window-size=1500,1000");
            window = Process.Start(info);
        }
        catch (Exception e) { MessageBox.Show($"無法開啟視窗：{e.Message}\n可改用瀏覽器開啟 {url}", "NetWatch", MessageBoxButtons.OK, MessageBoxIcon.Warning); }
    }

    void SetLevel(string lv, string title)
    {
        status.Text = title;
        string tip = $"NetWatch：{title}";
        icon.Text = tip.Length > 120 ? tip[..120] : tip;
        if (lv == level) return;
        level = lv;
        var color = lv switch { "good" => Color.FromArgb(53, 208, 127), "warning" => Color.FromArgb(251, 179, 21), "serious" => Color.FromArgb(241, 138, 89), "critical" => Color.FromArgb(255, 85, 88), _ => Color.FromArgb(138, 163, 179) };
        using var bmp = new Bitmap(32, 32);
        using (var g = Graphics.FromImage(bmp))
        {
            g.SmoothingMode = SmoothingMode.AntiAlias;
            using var fill = new SolidBrush(Color.FromArgb(7, 24, 39)); using var pen = new Pen(color, 3f); using var dot = new SolidBrush(color);
            g.FillEllipse(fill, 2, 2, 28, 28); g.DrawEllipse(pen, 2, 2, 27, 27); g.FillEllipse(dot, 10, 10, 12, 12);
        }
        nint h = bmp.GetHicon();
        var old = icon.Icon;
        using (var tmp = Icon.FromHandle(h)) icon.Icon = (Icon)tmp.Clone();
        old?.Dispose(); DestroyIcon(h);
    }

    void Fail(string message)
    {
        MessageBox.Show(message, "NetWatch", MessageBoxButtons.OK, MessageBoxIcon.Error);
        Quit();
    }

    void Quit()
    {
        if (quitting) return;
        quitting = true;
        timer.Stop(); icon.Visible = false;
        try { if (window is { HasExited: false }) { window.Refresh(); if (!window.CloseMainWindow() || !window.WaitForExit(3000)) window.Kill(true); } } catch (Exception e) when (e is InvalidOperationException or System.ComponentModel.Win32Exception) { }
        try { if (server is { HasExited: false }) { server.StandardInput.Close(); if (!server.WaitForExit(3000)) server.Kill(true); } } catch (Exception e) when (e is InvalidOperationException or System.ComponentModel.Win32Exception) { }
        icon.Dispose(); log?.Dispose();
        Environment.Exit(0);
    }

    [DllImport("user32.dll")] static extern bool SetForegroundWindow(nint h);
    [DllImport("user32.dll")] static extern bool ShowWindow(nint h, int cmd);
    [DllImport("user32.dll")] static extern bool IsIconic(nint h);
    [DllImport("user32.dll")] static extern bool DestroyIcon(nint h);
}
