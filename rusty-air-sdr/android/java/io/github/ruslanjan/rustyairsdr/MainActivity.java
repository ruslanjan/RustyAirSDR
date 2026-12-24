// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

package io.github.ruslanjan.rustyairsdr;

import android.Manifest;
import android.app.AlertDialog;
import android.app.DownloadManager;
import android.app.NativeActivity;
import android.content.ClipData;
import android.content.DialogInterface;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.os.Process;
import android.provider.DocumentsContract;
import android.provider.OpenableColumns;
import android.provider.Settings;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;

/**
 * The activity of RustyAirSDR. All of the app is in the native library (NativeActivity loads it); this class adds
 * what native code cannot do: the file picker of the system, whose answer comes to onActivityResult, the shared
 * folder of the recordings (sharedDir, openFolder), and the service that keeps the app running behind another app
 * (keepRunning, ReceiverService).
 *
 * The native code calls pickFile() and then takePicked() once for each frame until the answer is there. The picked
 * file is copied into the files folder of the app ("picked"), because the native code reads files by their path.
 * See docs/ANDROID.md.
 */
public class MainActivity extends NativeActivity {
    private static final int REQUEST_PICK = 0x5241;
    private static final int REQUEST_STORAGE = 0x5242;
    private static final int REQUEST_NOTIFICATIONS = 0x5243;
    /** The preference: the user answered the question for the notification permission. */
    private static final String ANSWERED = "answered_notifications";
    /** The question comes at most this many times in one run. */
    private static final int MOST_QUESTIONS = 3;
    /** Most bytes of a picked file (a long IQ recording). */
    private static final long MAX_BYTES = 8L * 1024 * 1024 * 1024;

    /** How often the question for the notification permission came in this run. */
    private int questions;
    /** The question is on the screen. */
    private boolean asking;
    /** The app's text about the storage permission is on the screen. */
    private boolean explaining;

    private final Object lock = new Object();
    /** A picker is open or its file is being copied. */
    private boolean busy;
    /** The answer: null = none yet, "" = the user picked nothing, "!text" = an error, else the paths of the copies, one on each line. */
    private String result;
    /** See pickCopied(). */
    private volatile long copied = -1;

    /**
     * Android destroys the activity (Back on an older Android, a change of the configuration that the manifest does
     * not list, "Don't keep activities", or the native code closed its window). The process ends here, so that the
     * next activity starts in a new process with a new native thread. There are two causes:
     * - NativeActivity.onDestroy() waits until the native thread (android_main) returns. That thread runs the window
     *   loop, which does not return for this event, so the wait would stop the thread of the user interface for ever.
     * - The window loop can be made only once in a process, so a second activity in this process cannot show the app.
     * Android starts the activity again in a new process when the user comes back to it.
     */
    @Override
    protected void onDestroy() {
        // no super.onDestroy(): see above
        endProcess();
    }

    /** Ends the process when the files of the recordings are closed (at once when nothing receives or records). */
    static void endProcess() {
        ReceiverService.finishFiles();
        Process.killProcess(Process.myPid());
    }

    /**
     * The app receives or records: it must run on when another app is on the screen (ReceiverService). "radio": the
     * samples come from USB or the network. Called from the native thread.
     */
    public void keepRunning(final String title, final String text, final boolean radio) {
        runOnUiThread(new Runnable() {
            @Override public void run() {
                askNotifications();
                ReceiverService.keep(MainActivity.this, title, text, radio);
            }
        });
    }

    /** The end of keepRunning(). Called from the native thread. */
    public void stopRunning() {
        runOnUiThread(new Runnable() {
            @Override public void run() {
                ReceiverService.release();
            }
        });
    }

    /** 1: the user pressed Stop in the notification; 2: the process ends, close the files; 0: nothing. Asked once. */
    public int takeAsk() {
        return ReceiverService.takeAsk();
    }

    /** The files are closed (after takeAsk() gave 2). */
    public void filesClosed() {
        ReceiverService.filesClosed();
    }

    /**
     * Android 13 and later show the notification with its Stop button only with a permission. The app asks for it
     * at the first start of the receiver, and again when the user left without an answer. Without it the app runs on
     * too, but shows no notification.
     */
    private void askNotifications() {
        if (Build.VERSION.SDK_INT < 33 || !hasWindowFocus()) return;
        if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) return;
        if (getPreferences(MODE_PRIVATE).getBoolean(ANSWERED, false) || asking || questions >= MOST_QUESTIONS) return;
        asking = true;
        questions++;
        requestPermissions(new String[] { Manifest.permission.POST_NOTIFICATIONS }, REQUEST_NOTIFICATIONS);
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(request, permissions, results);
        if (request == REQUEST_STORAGE && results.length > 0) {
            try {
                if (results[0] == PackageManager.PERMISSION_GRANTED) refused().delete(); else refused().createNewFile();
            } catch (IOException e) {
                // the next question comes without it too
            }
        }
        if (request != REQUEST_NOTIFICATIONS) return;
        asking = false;
        // no results: the question went away without an answer (the user opened another app)
        if (results.length == 0) return;
        getPreferences(MODE_PRIVATE).edit().putBoolean(ANSWERED, true).apply();
        // the notification was hidden until now
        ReceiverService.showAgain();
    }

    /**
     * The folder for the recordings and the exports, Download/RustyAirSDR on the shared storage: each file manager
     * opens it. Android 11 and later let an app write its own files there without a permission. Android 10 and
     * earlier need the storage permission: without it the answer is null, and with "ask" the app asks for it.
     * "button": the user pressed a button that needs it (see askStorage).
     * The answer is "" when the folder cannot be made.
     * Called from the native thread.
     */
    public String sharedDir(boolean ask, final boolean button) {
        if (Build.VERSION.SDK_INT < 30
                && checkSelfPermission(Manifest.permission.WRITE_EXTERNAL_STORAGE) != PackageManager.PERMISSION_GRANTED) {
            if (ask) {
                runOnUiThread(new Runnable() {
                    @Override public void run() {
                        askStorage(button);
                    }
                });
            }
            return null;
        }
        File dir = new File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), "RustyAirSDR");
        return dir.isDirectory() || dir.mkdirs() ? dir.getAbsolutePath() : "";
    }

    /** This file is there: the user refused the storage permission the last time. Not in the backup, for a new install asks again. */
    private File refused() {
        return new File(getNoBackupFilesDir(), "refused_storage");
    }

    /**
     * Says why the app needs the storage permission, then Android asks for it. When the user refused it for good,
     * Android does not ask any more: a button then leads to the settings of the app, and else nothing is shown.
     */
    private void askStorage(boolean button) {
        final String permission = Manifest.permission.WRITE_EXTERNAL_STORAGE;
        final boolean never = refused().exists() && !shouldShowRequestPermissionRationale(permission);
        if (explaining || isFinishing() || (never && !button)) return;
        explaining = true;
        String text = "RustyAirSDR saves recordings and pictures in Download/RustyAirSDR, where a file manager can open them. "
                + "Android needs your permission for that.";
        if (never) text += " In the settings of the app, tap Permissions > Storage > Allow.";
        AlertDialog d = new AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setMessage(text)
                .setNegativeButton("Not now", null)
                .setPositiveButton(never ? "Settings" : "Continue", new DialogInterface.OnClickListener() {
                    @Override public void onClick(DialogInterface dialog, int which) {
                        if (never) {
                            try {
                                startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", getPackageName(), null)));
                            } catch (Exception e) {
                                // a phone without this screen: the text in the app says where the setting is
                            }
                        } else {
                            requestPermissions(new String[] { permission }, REQUEST_STORAGE);
                        }
                    }
                })
                .create();
        d.setOnDismissListener(new DialogInterface.OnDismissListener() {
            @Override public void onDismiss(DialogInterface dialog) {
                explaining = false;
            }
        });
        d.show();
    }

    /** Shows a folder of the shared storage in the file manager, else the downloads. False: nothing opened. */
    public boolean openFolder(String path) {
        String root = Environment.getExternalStorageDirectory().getAbsolutePath() + "/";
        if (!path.startsWith(root) || path.startsWith(root + "Android/")) return false;
        Intent folder = new Intent(Intent.ACTION_VIEW);
        folder.setDataAndType(
                DocumentsContract.buildDocumentUri("com.android.externalstorage.documents", "primary:" + path.substring(root.length())),
                DocumentsContract.Document.MIME_TYPE_DIR);
        for (Intent i : new Intent[] { folder, new Intent(DownloadManager.ACTION_VIEW_DOWNLOADS) }) {
            try {
                startActivity(i);
                return true;
            } catch (Exception e) {
                // no app for it: try the next one
            }
        }
        return false;
    }

    /**
     * Opens the file picker; "pair" lets the user pick two files together (a SigMF recording). Returns false when a
     * picker is open already. Called from the native thread.
     */
    public boolean pickFile(final boolean pair) {
        synchronized (lock) {
            if (busy) return false;
            busy = true;
            result = null;
        }
        runOnUiThread(new Runnable() {
            @Override public void run() {
                // the document picker of the system; some phones have only the older "get content" picker
                for (String action : new String[] { Intent.ACTION_OPEN_DOCUMENT, Intent.ACTION_GET_CONTENT }) {
                    try {
                        Intent i = new Intent(action);
                        i.addCategory(Intent.CATEGORY_OPENABLE);
                        i.setType("*/*");
                        i.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, pair);
                        // start in the recordings folder; the picker ignores a folder that is not there
                        if (pair) i.putExtra(DocumentsContract.EXTRA_INITIAL_URI, DocumentsContract.buildDocumentUri(
                                "com.android.externalstorage.documents", "primary:Download/RustyAirSDR/Recordings"));
                        startActivityForResult(i, REQUEST_PICK);
                        return;
                    } catch (Exception e) {
                        // try the next one
                    }
                }
                answer("!this phone has no file picker");
            }
        });
        return true;
    }

    /** The bytes copied of the picked files; -1 while none are being copied. Called from the native thread. */
    public long pickCopied() {
        return copied;
    }

    /** The answer of the picker, once (see the field "result"); null while there is none. */
    public String takePicked() {
        synchronized (lock) {
            String r = result;
            result = null;
            return r;
        }
    }

    private void answer(String r) {
        synchronized (lock) {
            result = r;
            busy = false;
            copied = -1;
        }
    }

    @Override
    protected void onActivityResult(int request, int code, Intent data) {
        super.onActivityResult(request, code, data);
        if (request != REQUEST_PICK) return;
        final List<Uri> uris = new ArrayList<>();
        if (code == RESULT_OK && data != null) {
            // more than one picked file comes in the clip data, one file in either place
            ClipData clip = data.getClipData();
            for (int i = 0; clip != null && i < clip.getItemCount(); i++) uris.add(clip.getItemAt(i).getUri());
            if (uris.isEmpty() && data.getData() != null) uris.add(data.getData());
        }
        if (uris.isEmpty()) {
            answer("");
            return;
        }
        if (uris.size() > 2) {
            answer("!more than two files were picked. Pick one file, or the two files of a SigMF recording");
            return;
        }
        copied = 0;
        // the copy of a long recording takes time: not on the thread of the user interface
        new Thread(new Runnable() {
            @Override public void run() {
                String r;
                try {
                    r = copy(uris);
                } catch (Exception e) {
                    r = String.valueOf(e.getMessage()).contains("ENOSPC") ? "!the storage of the phone is full. The app makes a copy of a picked file: delete something else on the phone, then pick again" : "!" + e;
                }
                answer(r);
            }
        }, "pick-copy").start();
    }

    /** The file name of a picked document without a folder part. */
    private String nameOf(Uri uri) {
        String name = null;
        try (Cursor c = getContentResolver().query(uri, new String[] { OpenableColumns.DISPLAY_NAME }, null, null, null)) {
            if (c != null && c.moveToFirst()) name = c.getString(0);
        } catch (Exception e) {
            // no name: use the last part of the address
        }
        if (name == null || name.isEmpty()) name = uri.getLastPathSegment();
        if (name == null) name = "file";
        name = name.substring(Math.max(name.lastIndexOf('/'), name.lastIndexOf('\\')) + 1).replace(':', '_').replace('\n', '_');
        return name.isEmpty() || name.startsWith(".") ? "file" + name : name;
    }

    /**
     * Copies the documents into a new folder in "picked" and returns the paths of the copies. The copies of earlier
     * picks stay, because one can be the open recording; the native code deletes them after a good pick.
     */
    private String copy(List<Uri> uris) throws Exception {
        File base = getExternalFilesDir(null);
        if (base == null) base = getCacheDir();
        File dir = new File(new File(base, "picked"), Long.toString(System.currentTimeMillis()));
        if (!dir.isDirectory() && !dir.mkdirs()) return "!the folder " + dir + " could not be made";
        String r = "!the copy did not end";
        try {
            r = copy(uris, dir);
        } finally {
            if (r.startsWith("!")) {
                // copies of a pick that failed (the storage is full) only take space
                File[] part = dir.listFiles();
                if (part != null) for (File f : part) f.delete();
                dir.delete();
            }
        }
        return r;
    }

    private String copy(List<Uri> uris, File dir) throws Exception {
        StringBuilder paths = new StringBuilder();
        long left = MAX_BYTES;
        for (Uri uri : uris) {
            File to = new File(dir, nameOf(uri));
            try (InputStream in = getContentResolver().openInputStream(uri)) {
                if (in == null) return "!the file could not be opened";
                try (OutputStream out = new FileOutputStream(to)) {
                    byte[] b = new byte[1 << 16];
                    for (int n; (n = in.read(b)) >= 0; ) {
                        left -= n;
                        if (left < 0) return "!the file is too large";
                        out.write(b, 0, n);
                        copied = MAX_BYTES - left;
                    }
                }
            }
            if (paths.length() > 0) paths.append('\n');
            paths.append(to.getAbsolutePath());
        }
        return paths.toString();
    }
}
