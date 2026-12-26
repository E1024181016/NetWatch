package app.netwatch.monitor;

import android.content.Context;
import android.content.SharedPreferences;
import android.net.ConnectivityManager;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.RouteInfo;
import android.net.TrafficStats;
import android.os.Bundle;
import android.speech.tts.TextToSpeech;
import java.net.Inet4Address;
import java.net.Inet6Address;
import java.net.InetAddress;
import java.util.Locale;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** 監測核心（Rust）與系統之間的橋接；整個程序只啟動一次。 */
final class Core {
    static { System.loadLibrary("netwatch_core"); }
    private static native String start(String home);
    private static native void network(String id, String name, String gateway, String dns, boolean metered);
    private static native void active(boolean on);
    private static native void background(boolean on);
    private static native void check(boolean metered);
    private static native String next();
    static native byte[] request(String method, String url);

    static volatile String level = "learning", title = "啟動中";
    static volatile boolean visible;
    private static String error;
    private static boolean started;
    private static Context app;
    private static Network current;
    private static NetworkCapabilities caps;
    private static LinkProperties link;

    /** 由 Rust 呼叫 */
    static long[] counters() { return new long[] { TrafficStats.getTotalRxBytes(), TrafficStats.getTotalTxBytes() }; }

    private static final Object VOICE = new Object();
    private static TextToSpeech tts;
    /** 由 Rust 呼叫：以系統的文字轉語音唸出，空字串代表停止；回傳錯誤說明 */
    static String speak(String text, int volume, int rate) {
        synchronized (VOICE) {
            if (text.isEmpty()) { if (tts != null) tts.stop(); return ""; }
            if (tts == null) {
                CountDownLatch ready = new CountDownLatch(1);
                int[] got = { TextToSpeech.ERROR };
                TextToSpeech t = new TextToSpeech(app, s -> { got[0] = s; ready.countDown(); });
                try { ready.await(6, TimeUnit.SECONDS); } catch (InterruptedException e) { /* 視為沒有準備好 */ }
                if (got[0] != TextToSpeech.SUCCESS) { t.shutdown(); return "手機沒有可用的文字轉語音功能"; }
                if (t.setLanguage(Locale.TAIWAN) < TextToSpeech.LANG_AVAILABLE) { t.shutdown(); return "手機的文字轉語音沒有中文，請到系統設定下載"; }
                tts = t;
            }
            tts.setSpeechRate(rate < 0 ? .8f : rate > 0 ? 1.35f : 1f);
            Bundle b = new Bundle();
            b.putFloat(TextToSpeech.Engine.KEY_PARAM_VOLUME, volume / 100f);
            if (tts.speak(text, TextToSpeech.QUEUE_ADD, b, "netwatch") == TextToSpeech.SUCCESS) return "";
            tts.shutdown(); tts = null; // 語音服務中斷時，下次重新連接
            return "無法播放語音";
        }
    }

    /** 回傳錯誤說明，成功時為空字串 */
    static synchronized String ensure(Context c) {
        if (started) return error;
        started = true;
        app = c.getApplicationContext();
        ConnectivityManager cm = app.getSystemService(ConnectivityManager.class);
        current = cm.getActiveNetwork();
        if (current != null) { caps = cm.getNetworkCapabilities(current); link = cm.getLinkProperties(current); }
        background(isBackground(app));
        push();
        error = start(app.getFilesDir().getPath());
        cm.registerDefaultNetworkCallback(new ConnectivityManager.NetworkCallback() {
            @Override public void onCapabilitiesChanged(Network n, NetworkCapabilities x) { update(n, x, null); }
            @Override public void onLinkPropertiesChanged(Network n, LinkProperties x) { update(n, null, x); }
            @Override public void onLost(Network n) { lost(n); }
        });
        Thread t = new Thread(Core::pump, "notes");
        t.setDaemon(true);
        t.start();
        return error;
    }
    private static synchronized void update(Network n, NetworkCapabilities x, LinkProperties l) {
        if (!n.equals(current)) { current = n; caps = null; link = null; }
        if (x != null) caps = x;
        if (l != null) link = l;
        if (caps != null && link != null) push();
    }
    private static synchronized void lost(Network n) { if (n.equals(current)) { current = null; caps = null; link = null; push(); } }
    private static String sent = "";
    private static void push() {
        String id = "", name = "", gateway = "", dns = "";
        boolean metered = false;
        if (caps != null && link != null) {
            for (RouteInfo r : link.getRoutes()) if (r.isDefaultRoute() && r.getGateway() instanceof Inet4Address && !r.getGateway().isAnyLocalAddress()) gateway = r.getGateway().getHostAddress();
            StringBuilder b = new StringBuilder();
            for (InetAddress a : link.getDnsServers()) {
                String s = a.getHostAddress();
                int i = s.indexOf('%');
                if (i >= 0) { int scope = ((Inet6Address) a).getScopeId(); if (scope == 0) continue; s = s.substring(0, i) + "%" + scope; }
                b.append(s).append(' ');
            }
            dns = b.toString().trim();
            metered = !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED);
            // 無線網路以閘道區分；不讀取 Wi-Fi 名稱，因為那需要定位權限
            if (caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) { id = "vpn:"; name = "VPN"; gateway = ""; }
            else if (caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)) { id = "cell:"; name = "行動網路"; gateway = ""; }
            else if (caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) { id = "wifi-" + gateway + ":"; name = "Wi-Fi"; }
            else { id = "lan-" + gateway + ":"; name = "有線網路"; }
        }
        String key = id + name + gateway + metered + "|" + dns;
        if (key.equals(sent)) return;
        sent = key;
        network(id, name, gateway, dns, metered);
    }

    static void setVisible(boolean on) { visible = on; active(on); }
    static void checkOnce() {
        ConnectivityManager cm = app.getSystemService(ConnectivityManager.class);
        check(cm.isActiveNetworkMetered());
    }
    private static SharedPreferences prefs(Context c) { return c.getSharedPreferences("app", Context.MODE_PRIVATE); }
    static boolean isBackground(Context c) { return prefs(c).getBoolean("background", false); }
    static void setBackground(Context c, boolean on) { prefs(c).edit().putBoolean("background", on).apply(); background(on); }

    private static void pump() {
        while (true) {
            String s = next();
            if (s.isEmpty()) continue;
            String[] p = s.split("\n", 4);
            if (p[0].equals("S")) {
                if (p[1].equals(level) && p[2].equals(title)) continue;
                level = p[1]; title = p[2];
                MonitorService.refresh(app);
            } else if (isBackground(app) && !visible) MonitorService.alert(app, p[1], p[2], p[3]);
        }
    }
    private Core() {}
}
