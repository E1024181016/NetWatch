package app.netwatch.monitor;

import android.content.Context;
import android.content.SharedPreferences;
import android.net.ConnectivityManager;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.RouteInfo;
import android.net.TrafficStats;
import java.net.Inet4Address;
import java.net.Inet6Address;
import java.net.InetAddress;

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
