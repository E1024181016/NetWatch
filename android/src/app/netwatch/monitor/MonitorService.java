package app.netwatch.monitor;

import android.app.AlarmManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;
import android.os.SystemClock;

/** 使用者開啟「背景監測」時才執行：每 15 分鐘喚醒一次，檢查完立即讓手機休眠。 */
public final class MonitorService extends Service {
    private static final String TICK = "tick", STOP = "stop";
    private static final long EVERY = 15 * 60_000L;
    private static final int ONGOING = 1;
    private static volatile boolean running;
    private volatile boolean checking;

    static void start(Context c) { c.startForegroundService(new Intent(c, MonitorService.class)); }
    static void stop(Context c) { c.stopService(new Intent(c, MonitorService.class)); }

    private static PendingIntent open(Context c) {
        return PendingIntent.getActivity(c, 0, new Intent(c, MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_IMMUTABLE);
    }
    private static PendingIntent action(Context c, String a, int code) {
        return PendingIntent.getService(c, code, new Intent(c, MonitorService.class).setAction(a), PendingIntent.FLAG_IMMUTABLE);
    }
    private static NotificationManager manager(Context c) {
        NotificationManager m = c.getSystemService(NotificationManager.class);
        m.createNotificationChannel(new NotificationChannel("status", "背景監測狀態", NotificationManager.IMPORTANCE_LOW));
        m.createNotificationChannel(new NotificationChannel("alert", "連線異常與海纜通報", NotificationManager.IMPORTANCE_DEFAULT));
        return m;
    }
    private static int color(String level) {
        switch (level) { case "good": return 0xff35d07f; case "warning": return 0xfffbb315; case "serious": return 0xfff18a59; case "critical": return 0xffff5558; default: return 0xff8aa3b3; }
    }
    private static Notification ongoing(Context c) {
        manager(c);
        return new Notification.Builder(c, "status").setSmallIcon(R.drawable.ic_stat).setColor(color(Core.level)).setContentTitle(Core.title).setContentText("背景監測中，每 15 分鐘檢查一次")
            .setContentIntent(open(c)).setOngoing(true).setOnlyAlertOnce(true).setShowWhen(false).addAction(new Notification.Action.Builder(null, "結束監測", action(c, STOP, 2)).build()).build();
    }
    static void refresh(Context c) { if (running) manager(c).notify(ONGOING, ongoing(c)); }
    static void alert(Context c, String level, String title, String detail) {
        manager(c).notify(title.hashCode() | 2, new Notification.Builder(c, "alert").setSmallIcon(R.drawable.ic_stat).setColor(color(level)).setContentTitle(title).setContentText(detail)
            .setStyle(new Notification.BigTextStyle().bigText(detail)).setContentIntent(open(c)).setAutoCancel(true).build());
    }

    @Override public int onStartCommand(Intent i, int flags, int id) {
        String a = i == null ? null : i.getAction();
        if (STOP.equals(a)) { Core.setBackground(this, false); stopSelf(); return START_NOT_STICKY; }
        String err = Core.ensure(this);
        try {
            if (Build.VERSION.SDK_INT >= 34) startForeground(ONGOING, ongoing(this), ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE); else startForeground(ONGOING, ongoing(this));
        } catch (IllegalStateException e) { stopSelf(); return START_NOT_STICKY; } // 系統不允許從背景重新啟動，下次開啟 App 時恢復
        if (!err.isEmpty() || !Core.isBackground(this)) { stopSelf(); return START_NOT_STICKY; }
        running = true;
        getSystemService(AlarmManager.class).setAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, SystemClock.elapsedRealtime() + EVERY, action(this, TICK, 1));
        if (TICK.equals(a) && !checking && !Core.visible) {
            checking = true;
            PowerManager.WakeLock w = getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "netwatch:check");
            w.acquire(120_000);
            new Thread(() -> { try { Core.checkOnce(); } finally { checking = false; if (w.isHeld()) w.release(); } }, "check").start();
        }
        return START_STICKY;
    }
    @Override public void onDestroy() {
        running = false;
        getSystemService(AlarmManager.class).cancel(action(this, TICK, 1));
        super.onDestroy();
    }
    @Override public IBinder onBind(Intent i) { return null; }
}
