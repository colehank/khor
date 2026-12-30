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
import java.util.concurrent.TimeoutException;
import org.json.JSONArray;
import org.json.JSONObject;

/** Test-only persistent observation. Never injects input or changes IME/settings. */
public final class SystemImeAutomation extends Instrumentation {
    private String keyboard;
    private GboardLayout.Result observed;
    private Rect observedWindow;
    private final List<GboardLayout.Key> observedKeys = new ArrayList<>();
    private int recognizedLabels, unknownClickLabels;
    private int rootChildren, nullChildren, foreignNodes, enabledClicks, visibleClicks, eligibleClicks;
    private final List<Rect> otherClickBounds = new ArrayList<>();

    private boolean gboard() { return keyboard.equals("com.google.android.inputmethod.latin"); }
    private String family() { return gboard() ? "gboard-package" : keyboard.equals("com.android.inputmethod.latin") ? "aosp-latin-package" : "other-preinstalled"; }
    private UiAutomation automation;
    private AccessibilityNodeInfo initialEditor, sampledEditor;
    private int initialEditorWindow = -1;
    private boolean firstEditorPhase = true, editorIdentityConfirmed, editorWindowFocused;
    private long deadline;
    private int sequence, budget;
    private int nodes, virtualKeys, genericViews, buttons;
    private int literalClassKeys, textEntryKeys, textEntryWithoutClick, nonEntryClickActions, clickableWithoutAction;
    private boolean enabled, includeUnimportant, interactiveWindows, idleConfirmed, cacheCleared;
    private String phase = "observer-connect-failed";
    private static final String PACKAGE = "dev.khor.rebuild.terminal";
    private static final String[] REQUESTS = {"editor", "a", "b", "space", "editor-readonly", "keyboard"};

    @Override public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        keyboard = arguments.getString("keyboard", "");
        try { budget = Integer.parseInt(arguments.getString("budget", "0")); }
        catch (NumberFormatException invalid) { budget = 0; }
        start();
    }

    private JSONObject result(String request, String status) throws Exception {
        JSONObject result = new JSONObject().put("ime_family", family())
                .put("geometry_mode", gboard() && !request.startsWith("editor") ? "gboard-observed-qwerty" : "public-text-entry")
                .put("recognized_labels", recognizedLabels).put("unknown_click_labels", unknownClickLabels)
                .put("root_children", rootChildren).put("null_children", nullChildren).put("foreign_nodes", foreignNodes)
                .put("enabled_click_nodes", enabledClicks).put("visible_click_nodes", visibleClicks)
                .put("eligible_click_nodes", eligibleClicks)
                .put("request", request).put("status", status).put("sequence", sequence++)
                .put("accessibility_enabled", enabled).put("include_unimportant", includeUnimportant)
                .put("interactive_windows", interactiveWindows).put("idle_confirmed", idleConfirmed)
                .put("cache_cleared", cacheCleared).put("nodes", nodes)
                .put("virtual_keys", virtualKeys).put("generic_views", genericViews).put("buttons", buttons)
                .put("literal_class_keys", literalClassKeys).put("text_entry_keys", textEntryKeys)
                .put("text_entry_without_click", textEntryWithoutClick)
                .put("non_entry_click_actions", nonEntryClickActions).put("clickable_without_action", clickableWithoutAction);
        if (request.equals("editor")) result.put("editor_identity_confirmed", editorIdentityConfirmed)
                .put("window_focused", editorWindowFocused);
        if (observed != null) {
            JSONArray geometry = new JSONArray(), fixed = new JSONArray();
            for (int[] row : observed.rowGeometry) geometry.put(new JSONArray(row));
            for (int i = 0; i < Math.min(128, observed.diagnosticKeys.size()); i++) {
                GboardLayout.Key key = observed.diagnosticKeys.get(i);
                fixed.put(new JSONObject().put("name", key.token < 26 ? String.valueOf((char)('a' + key.token)) : "space")
                        .put("kind", key.token < 26 ? "letter" : key.token == 26 ? "space-token" : "english-us-token")
                        .put("case", key.token < 26 ? key.upper ? "upper" : "lower" : "not-letter")
                        .put("bounds", bounds(key)));
            }
            result.put("row_matches", new JSONArray(observed.matched)).put("row_layouts", new JSONArray(observed.rows))
                    .put("layout_count", observed.layouts).put("space_kind", observed.space).put("letter_case", observed.letterCase)
                    .put("row_geometry", geometry).put("row_rejections", new JSONArray(observed.rowReasons))
                    .put("layout_rejection", observed.rejection).put("fixed_keys", fixed)
                    .put("fixed_keys_truncated", observed.diagnosticKeys.size() > 128);
            if (observedWindow != null) result.put("observed_window", new JSONArray(new int[]{
                    observedWindow.left, observedWindow.top, observedWindow.right, observedWindow.bottom}));
            if (observed.status.equals("qwerty-ready")) {
                JSONArray layout = new JSONArray();
                for (GboardLayout.Key key : observed.keys) layout.put(bounds(key));
                result.put("layout", layout);
            }
        }
        return result;
    }

    private void report(String request, String status, Rect key, Rect window, int rotation) throws Exception {
        JSONObject result = result(request, status);
        if (key != null && window != null) {
            result.put("key", new JSONArray(new int[]{key.left, key.top, key.right, key.bottom}));
            result.put("window", new JSONArray(new int[]{window.left, window.top, window.right, window.bottom}));
            result.put("provider", request.startsWith("editor") ? "terminal-view" : gboard() ? "gboard-qwerty-key" : "latin-key");
            result.put("rotation", rotation).put("display", 0).put("touch_exploration", false);
        }
        write(result);
    }

    private void write(JSONObject result) throws Exception {
        // Only fixed tokens, bounded counts and synthetic key/window geometry.
        try (FileOutputStream stream = getTargetContext().openFileOutput("ime-automation.tmp", 0)) {
            stream.write(result.toString().getBytes(StandardCharsets.US_ASCII));
        }
        if (!new File(getTargetContext().getFilesDir(), "ime-automation.tmp").renameTo(
                new File(getTargetContext().getFilesDir(), "ime-automation.json")))
            throw new IllegalStateException("report-replace");
    }

    private boolean clickAction(AccessibilityNodeInfo node) {
        for (AccessibilityNodeInfo.AccessibilityAction action : node.getActionList())
            if (action.getId() == AccessibilityNodeInfo.AccessibilityAction.ACTION_CLICK.getId()) return true;
        return false;
    }

    private boolean label(AccessibilityNodeInfo node, String request) {
        // Filter the provider before reading a label; do not inspect unrelated
        // system buttons, candidate/onboarding text or other controls.
        boolean entry = node.isTextEntryKey(), click = clickAction(node);
        if (!SystemImeLabels.provider(node.getClassName(), request, entry, click)) return false;
        return SystemImeLabels.matches(node.getClassName(), node.getContentDescription(), request, entry, click);
    }

    private void collect(AccessibilityNodeInfo node, String owner, String request,
                         List<Rect> matches, int[] remaining, List<List<Rect>> keyboard) {
        if (--remaining[0] < 0) {
            if (node != null) node.recycle();
            throw new IllegalStateException("node-limit");
        }
        if (node == null) { nullChildren++; return; }
        try {
            // Do not traverse text/children of any other package.
            if (node.getPackageName() == null || !owner.contentEquals(node.getPackageName())) { foreignNodes++; return; }
            nodes++;
            if (node.getClassName() != null && "android.view.View".contentEquals(node.getClassName())) genericViews++;
            if (node.getClassName() != null && "android.widget.Button".contentEquals(node.getClassName())) buttons++;
            if (node.getClassName() != null && "com.android.inputmethod.keyboard.Key".contentEquals(node.getClassName())) literalClassKeys++;
            boolean entry = node.isTextEntryKey(), click = clickAction(node);
            if (entry) textEntryKeys++;
            if (entry && !click) textEntryWithoutClick++;
            if (!entry && click) nonEntryClickActions++;
            if (node.isClickable() && !click) clickableWithoutAction++;
            boolean enabledNode = node.isEnabled(), visibleNode = node.isVisibleToUser();
            if (click && enabledNode) enabledClicks++;
            if (click && visibleNode) visibleClicks++;
            if (click && enabledNode && visibleNode) eligibleClicks++;
            if (textEntryKeys > 256) throw new IllegalStateException("entry-limit");
            if (gboard() && !request.startsWith("editor") && click && enabledNode && visibleNode) {
                // Only this selected IME's actionable nodes. Immediately reduce
                // public labels to a fixed token; never retain arbitrary text.
                CharSequence description = node.getContentDescription();
                if (description == null || description.length() == 0) description = node.getText();
                int token = GboardLayout.token(description);
                if (token < 0) {
                    unknownClickLabels++;
                    Rect bounds = new Rect();
                    node.getBoundsInScreen(bounds);
                    otherClickBounds.add(bounds);
                } else {
                    recognizedLabels++;
                    Rect bounds = new Rect();
                    node.getBoundsInScreen(bounds);
                    observedKeys.add(new GboardLayout.Key(token, GboardLayout.upper(description),
                            bounds.left, bounds.top, bounds.right, bounds.bottom));
                }
            }
            boolean realKey = entry && click;
            if (realKey) {
                remaining[1]++;
                virtualKeys++;
                if (virtualKeys > 256) throw new IllegalStateException("key-limit");
                if (request.equals("keyboard")) {
                    CharSequence description = node.getContentDescription();
                    String[] names = {"a", "b", "space"};
                    for (int i = 0; i < names.length; i++) {
                        if (SystemImeLabels.matches(node.getClassName(), description, names[i], node.isTextEntryKey(), clickAction(node)) &&
                                node.isEnabled() && node.isVisibleToUser()) {
                            Rect bounds = new Rect();
                            node.getBoundsInScreen(bounds);
                            keyboard.get(i).add(bounds);
                        }
                    }
                }
            }
            boolean matched = label(node, request);
            if (matched) remaining[2]++;
            if (matched && node.isEnabled() && node.isVisibleToUser()) {
                Rect bounds = new Rect();
                node.getBoundsInScreen(bounds);
                matches.add(bounds);
                if (request.equals("editor") && sampledEditor == null)
                    sampledEditor = AccessibilityNodeInfo.obtain(node);
            }
            for (int i = 0; i < node.getChildCount(); i++)
                collect(node.getChild(i), owner, request, matches, remaining, keyboard);
        } finally { node.recycle(); }
    }

    private void query(String request) throws Exception {
        editorIdentityConfirmed = editorWindowFocused = false;
        if (!request.equals("editor")) firstEditorPhase = false;
        if (request.equals("editor") && !firstEditorPhase) {
            report(request, "editor-initial-phase-ended", null, null, 0); return;
        }
        if (request.equals("editor")) {
            // Match the old dump's initial idle barrier, once on this same
            // connection before the keyboard is first shown. No IME restart.
            long remaining = deadline - SystemClock.uptimeMillis();
            if (remaining <= 0) throw new IllegalStateException("observer-deadline");
            automation.waitForIdle(1000, Math.min(10000, remaining));
        }
        AccessibilityManager manager = getTargetContext().getSystemService(AccessibilityManager.class);
        enabled = manager.isEnabled();
        AccessibilityServiceInfo service = automation.getServiceInfo();
        includeUnimportant = service != null && (service.flags & AccessibilityServiceInfo.FLAG_INCLUDE_NOT_IMPORTANT_VIEWS) != 0;
        interactiveWindows = service != null && (service.flags & AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS) != 0;
        nodes = virtualKeys = genericViews = buttons = 0;
        recognizedLabels = unknownClickLabels = 0;
        rootChildren = nullChildren = foreignNodes = enabledClicks = visibleClicks = eligibleClicks = 0;
        idleConfirmed = cacheCleared = false;
        observed = gboard() && !request.startsWith("editor") ? new GboardLayout.Result() : null;
        observedWindow = null;
        observedKeys.clear();
        otherClickBounds.clear();
        literalClassKeys = textEntryKeys = textEntryWithoutClick = nonEntryClickActions = clickableWithoutAction = 0;
        if (!enabled || !includeUnimportant || !interactiveWindows) {
            report(request, "observer-not-enabled", null, null, 0); return;
        }
        if (manager.isTouchExplorationEnabled()) {
            report(request, "touch-exploration-enabled", null, null, 0); return;
        }
        if (gboard() && !request.startsWith("editor")) {
            long remaining = deadline - SystemClock.uptimeMillis();
            if (remaining <= 0) throw new IllegalStateException("observer-deadline");
            try {
                // Public event-stream quiet barrier; no action or IME restart.
                // Both bounds are slices of the one original outer deadline.
                automation.waitForIdle(Math.min(100, remaining), Math.min(500, remaining));
                idleConfirmed = true;
            } catch (TimeoutException busy) {
                report(request, "observer-tree-busy", null, null, 0); return;
            }
        }
        if (!automation.clearCache()) {
            report(request, "observer-cache-unavailable", null, null, 0); return;
        }
        cacheCleared = true;
        boolean editor = request.startsWith("editor");
        String owner = editor ? PACKAGE : keyboard;
        int type = editor ? AccessibilityWindowInfo.TYPE_APPLICATION : AccessibilityWindowInfo.TYPE_INPUT_METHOD;
        List<AccessibilityWindowInfo> windows = automation.getWindows();
        AccessibilityWindowInfo selected = null;
        List<Rect> matches = new ArrayList<>();
        int[] remaining = {2048, 0, 0};
        List<List<Rect>> keyboardKeys = new ArrayList<>();
        for (int i = 0; i < 3; i++) keyboardKeys.add(new ArrayList<>());
        try {
            for (AccessibilityWindowInfo window : windows) {
                if (window.getDisplayId() != 0 || window.getType() != type ||
                        (editor && !window.isFocused())) continue;
                AccessibilityNodeInfo root = window.getRoot();
                if (root == null) continue;
                if (root.getPackageName() == null || !owner.contentEquals(root.getPackageName())) { root.recycle(); continue; }
                if (selected != null) { root.recycle(); report(request, editor ? "editor-window-ambiguous" : "window-ambiguous", null, null, 0); return; }
                selected = window;
                rootChildren = root.getChildCount();
                if (rootChildren > 2048) { root.recycle(); throw new IllegalStateException("root-limit"); }
                collect(root, owner, request, matches, remaining, keyboardKeys);
            }
            if (selected == null) { report(request, editor ? "editor-window-missing" : "window-missing", null, null, 0); return; }
            if (gboard() && !editor) {
                Rect frame = new Rect();
                selected.getBoundsInScreen(frame);
                observedWindow = frame;
                observed = GboardLayout.find(observedKeys);
                if (!observed.status.equals("qwerty-ready")) { report(request, observed.status, null, null, 0); return; }
                if (!GboardLayout.fitsWindow(observed, frame.left, frame.top, frame.right, frame.bottom)) {
                    report(request, "qwerty-window-shape", null, null, 0); return;
                }
                for (GboardLayout.Key key : observed.keys) {
                    Rect bounds = rect(key);
                    String failure = keyFailure(bounds, frame, selected, windows);
                    if (failure != null) { report(request, failure, null, null, 0); return; }
                    for (Rect covering : otherClickBounds)
                        if (Rect.intersects(bounds, covering)) { report(request, "qwerty-key-covered", null, null, 0); return; }
                    // Reject partial coverage too: all 27 actual keys must be
                    // exposed, not only the three eventual tap centers.
                    for (AccessibilityWindowInfo window : windows) {
                        if (window.getDisplayId() != 0 || window.getLayer() <= selected.getLayer()) continue;
                        Rect covering = new Rect();
                        window.getBoundsInScreen(covering);
                        if (Rect.intersects(bounds, covering)) { report(request, "key-occluded", null, null, 0); return; }
                    }
                }
                if (request.equals("keyboard")) {
                    JSONArray keys = new JSONArray().put(bounds(observed.keys[0])).put(bounds(observed.keys[1])).put(bounds(observed.keys[26]));
                    write(result(request, "tree-ready").put("keys", keys)
                            .put("window", new JSONArray(new int[]{frame.left, frame.top, frame.right, frame.bottom}))
                            .put("display", 0).put("rotation", rotation()).put("touch_exploration", false));
                } else {
                    int index = request.equals("a") ? 0 : request.equals("b") ? 1 : 26;
                    report(request, "key-ready", rect(observed.keys[index]), frame, rotation());
                }
                return;
            }
            if (request.equals("keyboard")) {
                Rect frame = new Rect();
                selected.getBoundsInScreen(frame);
                JSONArray keys = new JSONArray();
                for (List<Rect> candidates : keyboardKeys) {
                    if (candidates.size() != 1) {
                        String status = candidates.size() > 1 ? "key-ambiguous" :
                                virtualKeys == 0 ? "virtual-keys-missing" : "key-description-unsupported";
                        report(request, status, null, null, 0); return;
                    }
                    Rect key = candidates.get(0);
                    String failure = keyFailure(key, frame, selected, windows);
                    if (failure != null) { report(request, failure, null, null, 0); return; }
                    keys.put(new JSONArray(new int[]{key.left, key.top, key.right, key.bottom}));
                }
                JSONObject result = result(request, "tree-ready").put("keys", keys)
                        .put("window", new JSONArray(new int[]{frame.left, frame.top, frame.right, frame.bottom}))
                        .put("display", 0).put("rotation", rotation()).put("touch_exploration", false);
                write(result);
                return;
            }
            if (matches.size() != 1) {
                String missing = editor ? (remaining[2] == 0 ? "editor-node-missing" : "editor-node-disabled-or-invisible") :
                        remaining[1] == 0 ? "virtual-keys-missing" :
                        remaining[2] == 0 ? "key-description-unsupported" : "key-disabled-or-invisible";
                String ambiguous = editor ? "editor-node-ambiguous" : "key-ambiguous";
                report(request, matches.isEmpty() ? missing : ambiguous, null, null, 0); return;
            }
            Rect key = matches.get(0), frame = new Rect();
            selected.getBoundsInScreen(frame);
            if (request.equals("editor")) {
                if (sampledEditor == null || sampledEditor.getWindowId() != selected.getId()) {
                    report(request, "editor-instance-changed", null, null, 0); return;
                }
                if (initialEditor == null) {
                    initialEditor = AccessibilityNodeInfo.obtain(sampledEditor);
                    initialEditorWindow = selected.getId();
                }
                editorWindowFocused = selected.isFocused();
                editorIdentityConfirmed = initialEditorWindow == selected.getId() && initialEditor.equals(sampledEditor);
                if (!editorIdentityConfirmed || !editorWindowFocused) {
                    report(request, "editor-instance-changed", null, null, 0); return;
                }
            }
            String failure = keyFailure(key, frame, selected, windows);
            if (request.equals("editor") && "key-outside-window".equals(failure)
                    && !key.isEmpty() && !frame.isEmpty() && key.left == frame.left && key.right == frame.right
                    && key.height() == frame.height() && Math.abs(key.top - frame.top) <= 16
                    && key.left >= 0 && key.top >= 0 && frame.top >= 0
                    && key.right <= 16384 && key.bottom <= 16384 && frame.bottom <= 16384) {
                for (AccessibilityWindowInfo window : windows) {
                    if (window.getDisplayId() != 0 || window.getLayer() <= selected.getLayer()) continue;
                    Rect covering = new Rect(); window.getBoundsInScreen(covering);
                    if (Rect.intersects(key, covering)) {
                        report(request, "key-occluded", null, null, 0); return;
                    }
                }
                report(request, "editor-startup-layout", key, frame, rotation()); return;
            }
            if (failure != null) { report(request, failure, key, frame, rotation()); return; }
            report(request, "key-ready", key, frame, rotation());
        } finally {
            if (sampledEditor != null) { sampledEditor.recycle(); sampledEditor = null; }
            for (AccessibilityWindowInfo window : windows) window.recycle();
        }
    }

    private static JSONArray bounds(GboardLayout.Key key) throws org.json.JSONException {
        return new JSONArray(new int[]{key.left, key.top, key.right, key.bottom});
    }

    private static Rect rect(GboardLayout.Key key) { return new Rect(key.left, key.top, key.right, key.bottom); }

    private int rotation() {
        return getTargetContext().getSystemService(android.view.WindowManager.class)
                .getDefaultDisplay().getRotation();
    }

    private String keyFailure(Rect key, Rect frame, AccessibilityWindowInfo selected,
                              List<AccessibilityWindowInfo> windows) {
        if (key.isEmpty() || !frame.contains(key)) return "key-outside-window";
        for (AccessibilityWindowInfo window : windows) {
            if (window.getDisplayId() != 0 || window.getLayer() <= selected.getLayer()) continue;
            Rect bounds = new Rect();
            window.getBoundsInScreen(bounds);
            if (bounds.contains(key.centerX(), key.centerY())) return "key-occluded";
        }
        return null;
    }

    @Override public void onStart() {
        try {
            if (!keyboard.matches("[A-Za-z0-9_.]+") || budget <= 0 || budget > 120000) throw new IllegalStateException("keyboard");
            deadline = SystemClock.uptimeMillis() + budget;
            automation = getUiAutomation(UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES);
            phase = "observer-configure-failed";
            AccessibilityServiceInfo info = automation.getServiceInfo();
            // Explicitly do NOT request touch exploration: taps must type, not select.
            info.flags = (info.flags | AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS |
                    AccessibilityServiceInfo.FLAG_INCLUDE_NOT_IMPORTANT_VIEWS) &
                    ~AccessibilityServiceInfo.FLAG_REQUEST_TOUCH_EXPLORATION_MODE;
            automation.setServiceInfo(info);
            AccessibilityManager manager = getTargetContext().getSystemService(AccessibilityManager.class);
            while (!manager.isEnabled() && SystemClock.uptimeMillis() < deadline) SystemClock.sleep(25);
            enabled = manager.isEnabled();
            AccessibilityServiceInfo actual = automation.getServiceInfo();
            includeUnimportant = actual != null && (actual.flags & AccessibilityServiceInfo.FLAG_INCLUDE_NOT_IMPORTANT_VIEWS) != 0;
            interactiveWindows = actual != null && (actual.flags & AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS) != 0;
            if (!enabled || !includeUnimportant || !interactiveWindows || manager.isTouchExplorationEnabled())
                throw new IllegalStateException("observer-not-enabled");
            report("startup", "ready", null, null, 0);
            // The caller's original two-minute outer gate remains authoritative.
            phase = "observer-query-failed";
            while (SystemClock.uptimeMillis() < deadline) {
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
            if (initialEditor != null) { initialEditor.recycle(); initialEditor = null; }
            // Instrumentation owns this automation connection; finish disconnects it.
            finish(0, new Bundle());
        }
    }
}
