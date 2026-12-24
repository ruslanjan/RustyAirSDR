// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

package io.github.ruslanjan.rustyairsdr;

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
import android.util.Log;

import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/**
 * The foreground service that keeps RustyAirSDR running while it receives or records and another app is on the
 * screen. Without it Android stops the process after some seconds, and a recording has a gap. The service does no
 * work of its own: the native code does (src/away.rs), and starts and ends it through MainActivity. Its notification
 * has a Stop button.
 *
 * All methods run on the main thread, except takeAsk() and filesClosed().
 */
public class ReceiverService extends Service {
    /** The answers of takeAsk(); src/android/service.rs has the same numbers. */
    private static final int ASK_STOP = 1;
    private static final int ASK_FINISH = 2;
    private static final String ACTION_STOP = "io.github.ruslanjan.rustyairsdr.STOP";
    private static final String CHANNEL = "receiver";
    private static final int NOTIFICATION = 1;
    /** Most seconds that the end of the process waits for the files. */
    private static final int LAST_FILES_S = 4;
    private static final String TAG = "RustyAirSDR";

    /** The native code has work: the service must run. */
    private static boolean wanted;
    /** The service was asked for, and onStartCommand did not come yet. */
    private static boolean starting;
    private static ReceiverService running;
    private static String title = "";
    private static String text = "";
    private static boolean radio;
    private static int ask;
    private static final CountDownLatch closed = new CountDownLatch(1);

    private PowerManager.WakeLock awake;

    /** Starts the service, or changes its notification. The native code calls it again each second. */
    static void keep(Context c, String newTitle, String newText, boolean newRadio) {
        boolean same = newTitle.equals(title) && newText.equals(text) && newRadio == radio;
        title = newTitle;
        text = newText;
        radio = newRadio;
        wanted = true;
        if (running != null) {
            if (!same) running.show();
        } else if (!starting) {
            forgetStop();
            try {
                c.startForegroundService(new Intent(c, ReceiverService.class));
                starting = true;
            } catch (RuntimeException e) {
                // Android refuses it to an app that is not on the screen: the next call tries again
                Log.w(TAG, "the background service did not start: " + e);
            }
        }
    }

    /** The user answered the question for the notification permission: show it now. */
    static void showAgain() {
        if (running != null) running.show();
    }

    /** The native code has no work now. */
    static void release() {
        wanted = false;
        if (running != null) running.end();
    }

    static synchronized int takeAsk() {
        int a = ask;
        ask = 0;
        return a;
    }

    /** A Stop that came when nothing ran must not end the next start. */
    private static synchronized void forgetStop() {
        if (ask == ASK_STOP) ask = 0;
    }

    private static synchronized void setAsk(int a) {
        ask = a;
    }

    /** The native code closed its files after ASK_FINISH. */
    static void filesClosed() {
        closed.countDown();
    }

    /** The process ends soon: waits until the native code closed the files of its recordings. */
    static void finishFiles() {
        if (!wanted) return;
        setAsk(ASK_FINISH);
        try {
            if (!closed.await(LAST_FILES_S, TimeUnit.SECONDS)) Log.w(TAG, "the files were not closed in time");
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
        release();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        starting = false;
        running = this;
        // always first: Android ends an app whose service does not do this at once
        show();
        if (wanted && intent != null && ACTION_STOP.equals(intent.getAction())) setAsk(ASK_STOP);
        if (!wanted) end();
        // a new process would have no receiver: Android must not start the service again by itself
        return START_NOT_STICKY;
    }

    private void show() {
        Notification n = notification();
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                int type = ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK;
                if (radio) type |= ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE;
                startForeground(NOTIFICATION, n, type);
            } else {
                startForeground(NOTIFICATION, n);
            }
        } catch (RuntimeException e) {
            Log.w(TAG, "the background service has no notification: " + e);
        }
        if (awake == null) {
            // the processor must not sleep while the screen is off
            awake = getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "RustyAirSDR:receiver");
            awake.setReferenceCounted(false);
            awake.acquire();
        }
    }

    private Notification notification() {
        NotificationChannel ch = new NotificationChannel(CHANNEL, "Receiving and recording", NotificationManager.IMPORTANCE_LOW);
        ch.setDescription("Shown while RustyAirSDR receives, records or transmits, also behind another app.");
        ch.setShowBadge(false);
        getSystemService(NotificationManager.class).createNotificationChannel(ch);
        PendingIntent open = PendingIntent.getActivity(this, 0, new Intent(this, MainActivity.class), PendingIntent.FLAG_IMMUTABLE);
        PendingIntent stop = PendingIntent.getService(
                this, 0, new Intent(this, ReceiverService.class).setAction(ACTION_STOP), PendingIntent.FLAG_IMMUTABLE);
        Notification.Builder b = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(getResources().getIdentifier("ic_notification", "drawable", getPackageName()))
                .setContentTitle(title)
                .setContentText(text)
                .setContentIntent(open)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setCategory(Notification.CATEGORY_SERVICE)
                .addAction(new Notification.Action.Builder(null, "Stop", stop).build());
        if (Build.VERSION.SDK_INT >= 31) b.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE);
        return b.build();
    }

    private void end() {
        if (awake != null) {
            awake.release();
            awake = null;
        }
        running = null;
        stopForeground(STOP_FOREGROUND_REMOVE);
        stopSelf();
    }

    /** The user swiped the app away. The window cannot open again in this process, so the process ends. */
    @Override
    public void onTaskRemoved(Intent rootIntent) {
        MainActivity.endProcess();
    }

    @Override
    public void onDestroy() {
        if (running == this) running = null;
        if (awake != null) awake.release();
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
