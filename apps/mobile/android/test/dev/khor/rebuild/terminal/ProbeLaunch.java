package dev.khor.rebuild.terminal;

import android.app.Activity;
import android.app.ActivityManager;
import android.app.ApplicationExitInfo;
import android.content.Intent;
import android.os.Build;
import android.os.Process;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.List;

/** Test-only lifecycle diagnostics. No terminal data, credentials or identifiers. */
final class ProbeLaunch {
    private ProbeLaunch() {}

    static void write(Activity app, String file, String value) {
        try (FileOutputStream stream = app.openFileOutput(file, Activity.MODE_PRIVATE)) {
            stream.write(value.getBytes(StandardCharsets.US_ASCII));
        } catch (IOException failure) {
            throw new IllegalStateException("cannot write test stage");
        }
    }

    static String read(Activity app, String file) {
        if (!app.getFileStreamPath(file).exists()) return "";
        try (FileInputStream stream = app.openFileInput(file)) {
            byte[] bytes = new byte[80];
            int length = stream.read(bytes);
            if (length > 0 && length < bytes.length && stream.read() == -1)
                return new String(bytes, 0, length, StandardCharsets.US_ASCII);
        } catch (IOException ignored) {}
        throw new IllegalStateException("invalid test stage");
    }

    static boolean record(Activity app, Intent intent, String event, boolean saved) {
        String previous = read(app, "process");
        String current = Long.toString(Process.getStartElapsedRealtime());
        boolean changed = !previous.isEmpty() && !current.equals(previous);
        int reason = -1;
        if (changed && Build.VERSION.SDK_INT >= 30) {
            ActivityManager manager = app.getSystemService(ActivityManager.class);
            List<ApplicationExitInfo> exits =
                    manager.getHistoricalProcessExitReasons(app.getPackageName(), 0, 1);
            if (!exits.isEmpty()) reason = exits.get(0).getReason();
        }
        write(app, "process", current);
        write(app, "launch", "event=" + event + " flags=" + Integer.toHexString(intent.getFlags())
                + " saved=" + (saved ? 1 : 0) + " changed=" + (changed ? 1 : 0)
                + " exit=" + reason + " orientation=" + app.getResources().getConfiguration().orientation);
        return changed;
    }
}
