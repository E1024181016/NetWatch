package app.netwatch.monitor;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.WindowInsets;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import java.io.ByteArrayInputStream;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.Map;

/** 顯示畫面。頁面與資料都由 App 內的核心直接提供，不經過網路。 */
public final class MainActivity extends Activity {
    private static final String HOST = "netwatch.localhost", HOME = "https://" + HOST + "/";
    private WebView web;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        String err = Core.ensure(this);
        if (!err.isEmpty()) { new AlertDialog.Builder(this).setTitle("NetWatch 無法啟動").setMessage(err).setPositiveButton("關閉", (d, w) -> finish()).setCancelable(false).show(); return; }
        if (Core.isBackground(this)) MonitorService.start(this);
        if ((getApplicationInfo().flags & ApplicationInfo.FLAG_DEBUGGABLE) != 0) WebView.setWebContentsDebuggingEnabled(true);
        show();
    }
    private void show() {
        web = new WebView(this);
        web.setBackgroundColor(getColor(R.color.bg));
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        s.setTextZoom(100);
        web.setWebViewClient(new Client());
        web.setOnApplyWindowInsetsListener((v, in) -> {
            if (Build.VERSION.SDK_INT >= 30) { Insets i = in.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime()); ((View) v.getParent()).setPadding(i.left, i.top, i.right, i.bottom); return WindowInsets.CONSUMED; }
            return v.onApplyWindowInsets(in);
        });
        if (Build.VERSION.SDK_INT >= 30) getWindow().setDecorFitsSystemWindows(false);
        setContentView(web);
        web.loadUrl(HOME);
    }

    private final class Client extends WebViewClient {
        @Override public WebResourceResponse shouldInterceptRequest(WebView v, WebResourceRequest r) {
            Uri u = r.getUrl();
            if (!HOST.equals(u.getHost())) return reply(403, "text/plain", "no-store", new byte[0], 0); // 頁面不需要任何外部資源
            boolean post = "POST".equals(r.getMethod());
            if (post && "/app/background".equals(u.getPath())) {
                boolean on = "1".equals(u.getQueryParameter("on"));
                runOnUiThread(() -> background(on));
                return reply(200, "application/json", "no-store", ("{\"background\":" + on + "}").getBytes(StandardCharsets.UTF_8), 0);
            }
            String path = u.getEncodedPath() + (u.getEncodedQuery() == null ? "" : "?" + u.getEncodedQuery());
            byte[] b = Core.request(r.getMethod(), path);
            // 前三行為狀態碼、類型、快取
            String[] h = new String[3];
            int at = 0;
            for (int i = 0; i < 3; i++) { int e = at; while (b[e] != '\n') e++; h[i] = new String(b, at, e - at, StandardCharsets.US_ASCII); at = e + 1; }
            return reply(Integer.parseInt(h[0]), h[1].split(";")[0], h[2], b, at);
        }
        private WebResourceResponse reply(int code, String mime, String cache, byte[] b, int at) {
            Map<String, String> h = new HashMap<>();
            h.put("Cache-Control", cache);
            h.put("X-Content-Type-Options", "nosniff");
            h.put("Content-Security-Policy", "default-src 'self'; style-src 'self' 'unsafe-inline'");
            return new WebResourceResponse(mime, "utf-8", code, code < 400 ? "OK" : "Error", h, new ByteArrayInputStream(b, at, b.length - at));
        }
        @Override public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) {
            Uri u = r.getUrl();
            if (HOST.equals(u.getHost())) return false;
            if ("https".equals(u.getScheme()) || "http".equals(u.getScheme())) try { startActivity(new Intent(Intent.ACTION_VIEW, u)); } catch (ActivityNotFoundException e) { /* 沒有瀏覽器 */ }
            return true;
        }
        /** 系統回收畫面程序時重建，監測不受影響 */
        @Override public boolean onRenderProcessGone(WebView v, RenderProcessGoneDetail d) { v.destroy(); show(); return true; }
    }

    private void background(boolean on) {
        Core.setBackground(this, on);
        if (!on) { MonitorService.stop(this); return; }
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) requestPermissions(new String[] { Manifest.permission.POST_NOTIFICATIONS }, 1);
        MonitorService.start(this);
    }
    @Override protected void onStart() { super.onStart(); Core.setVisible(true); if (web != null) web.onResume(); }
    @Override protected void onStop() { super.onStop(); if (web != null) web.onPause(); if (!isChangingConfigurations()) Core.setVisible(false); }
    @Override public void onBackPressed() { if (web != null && web.canGoBack()) web.goBack(); else super.onBackPressed(); }
    @Override protected void onDestroy() { if (web != null) web.destroy(); super.onDestroy(); }
}
