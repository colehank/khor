package dev.khor.rebuild.terminal;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.Instrumentation;
import android.app.UiAutomation;
import android.graphics.Rect;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.accessibility.AccessibilityManager;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import java.io.File;
import java.io.FileOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import org.json.JSONArray;
import org.json.JSONObject;

/** Test-only persistent observation. Never injects input or changes IME/settings. */
public final class SystemImeAutomation extends Instrumentation {
    private String keyboard;
    private UiAutomation automation;
    private int sequence, budget;
    private String phase = "observer-connect-failed";
    private static final String PACKAGE = "dev.khor.rebuild.terminal";
    private static final String[] REQUESTS = {"editor", "a", "b", "space", "editor-readonly"};

    @Override public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        keyboard = arguments.getString("keyboard", "");
        try { budget = Integer.parseInt(arguments.getString("budget", "0")); }
        catch (NumberFormatException invalid) { budget = 0; }
        start();
    }

    private void report(String request, String status, Rect key, Rect window, int rotation) throws Exception {
        JSONObject result = new JSONObject().put("request", request).put("status", status).put("sequence", sequence++);
        if (key != null && window != null) {
            result.put("key", new JSONArray(new int[]{key.left, key.top, key.right, key.bottom}));
            result.put("window", new JSONArray(new int[]{window.left, window.top, window.right, window.bottom}));
            result.put("provider", request.startsWith("editor") ? "terminal-view" : "latin-key");
            result.put("rotation", rotation).put("display", 0).put("touch_exploration", false);
        }
        // Only fixed request/status tokens and synthetic key/window geometry.
        try (FileOutputStream stream = getTargetContext().openFileOutput("ime-automation.tmp", 0)) {
            stream.write(result.toString().getBytes(StandardCharsets.US_ASCII));
        }
        if (!new File(getTargetContext().getFilesDir(), "ime-automation.tmp").renameTo(
                new File(getTargetContext().getFilesDir(), "ime-automation.json")))
            throw new IllegalStateException("report-replace");
    }

    private boolean label(AccessibilityNodeInfo node, String request) {
        CharSequence description = node.getContentDescription();
        if (description == null) return false;
        String value = description.toString();
        if (request.startsWith("editor")) return value.equals("终端") && node.getClassName() != null &&
                "dev.khor.rebuild.terminal.TerminalView".contentEquals(node.getClassName());
        if (node.getClassName() == null || !"com.android.inputmethod.keyboard.Key".contentEquals(node.getClassName())) return false;
        if (request.equals("space")) return value.equalsIgnoreCase("space") ||
                value.equalsIgnoreCase("spacebar") || value.equals(" ");
        return value.equals(request);
    }

    private void collect(AccessibilityNodeInfo node, String owner, String request,
                         List<Rect> matches, int[] remaining) {
        if (node == null) return;
        try {
            if (--remaining[0] < 0) throw new IllegalStateException("node-limit");
            // Do not traverse text/children of any other package.
            if (node.getPackageName() == null || !owner.contentEquals(node.getPackageName())) return;
            boolean realKey = node.getClassName() != null && "com.android.inputmethod.keyboard.Key".contentEquals(node.getClassName());
            if (realKey) remaining[1]++;
            if (label(node, request)) remaining[2]++;
            if (label(node, request) && node.isEnabled() && node.isVisibleToUser()) {
                Rect bounds = new Rect();
                node.getBoundsInScreen(bounds);
                matches.add(bounds);
            }
            for (int i = 0; i < node.getChildCount(); i++)
                collect(node.getChild(i), owner, request, matches, remaining);
        } finally { node.recycle(); }
    }

    private void query(String request) throws Exception {
        AccessibilityManager manager = getTargetContext().getSystemService(AccessibilityManager.class);
        if (manager.isTouchExplorationEnabled()) {
            report(request, "touch-exploration-enabled", null, null, 0); return;
        }
        boolean editor = request.startsWith("editor");
        String owner = editor ? PACKAGE : keyboard;
        int type = editor ? AccessibilityWindowInfo.TYPE_APPLICATION : AccessibilityWindowInfo.TYPE_INPUT_METHOD;
        List<AccessibilityWindowInfo> windows = automation.getWindows();
        AccessibilityWindowInfo selected = null;
        List<Rect> matches = new ArrayList<>();
        int[] remaining = {2048, 0, 0};
        try {
            for (AccessibilityWindowInfo window : windows) {
                if (window.getDisplayId() != 0 || window.getType() != type ||
                        (editor && !window.isFocused())) continue;
                AccessibilityNodeInfo root = window.getRoot();
                if (root == null) continue;
                if (root.getPackageName() == null || !owner.contentEquals(root.getPackageName())) { root.recycle(); continue; }
                if (selected != null) { root.recycle(); report(request, "window-ambiguous", null, null, 0); return; }
                selected = window;
                collect(root, owner, request, matches, remaining);
            }
            if (selected == null) { report(request, "window-missing", null, null, 0); return; }
            if (matches.size() != 1) {
                String missing = !editor && remaining[1] == 0 ? "virtual-keys-missing" :
                        remaining[2] == 0 ? "key-description-unsupported" : "key-disabled-or-invisible";
                report(request, matches.isEmpty() ? missing : "key-ambiguous", null, null, 0); return;
            }
            Rect key = matches.get(0), frame = new Rect();
            selected.getBoundsInScreen(frame);
            if (key.isEmpty() || !frame.contains(key)) {
                report(request, "key-outside-window", null, null, 0); return;
            }
            for (AccessibilityWindowInfo window : windows) {
                if (window.getDisplayId() != 0 || window.getLayer() <= selected.getLayer()) continue;
                Rect bounds = new Rect();
                window.getBoundsInScreen(bounds);
                if (bounds.contains(key.centerX(), key.centerY())) {
                    report(request, "key-occluded", null, null, 0); return;
                }
            }
            report(request, "key-ready", key, frame,
                    getTargetContext().getSystemService(android.view.WindowManager.class)
                            .getDefaultDisplay().getRotation());
        } finally { for (AccessibilityWindowInfo window : windows) window.recycle(); }
    }

    @Override public void onStart() {
        try {
            if (!keyboard.matches("[A-Za-z0-9_.]+") || budget <= 0 || budget > 120000) throw new IllegalStateException("keyboard");
            automation = getUiAutomation(UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES);
            phase = "observer-configure-failed";
            AccessibilityServiceInfo info = automation.getServiceInfo();
            // Explicitly do NOT request touch exploration: taps must type, not select.
            info.flags = (info.flags | AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS) &
                    ~AccessibilityServiceInfo.FLAG_REQUEST_TOUCH_EXPLORATION_MODE;
            automation.setServiceInfo(info);
            report("startup", "ready", null, null, 0);
            // The caller's original two-minute outer gate remains authoritative.
            long end = SystemClock.uptimeMillis() + budget;
            phase = "observer-query-failed";
            while (SystemClock.uptimeMillis() < end) {
                if (new File(getTargetContext().getFilesDir(), "ime-request-stop").exists()) break;
                for (String request : REQUESTS) {
                    File marker = new File(getTargetContext().getFilesDir(), "ime-request-" + request);
                    if (marker.delete()) query(request);
                }
                SystemClock.sleep(25);
            }
        } catch (Exception failure) {
            try { report("observer", phase, null, null, 0); } catch (Exception ignored) { }
        } finally {
            // Instrumentation owns this automation connection; finish disconnects it.
            finish(0, new Bundle());
        }
    }
}
