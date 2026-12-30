package dev.khor.rebuild.terminal;

import android.app.Activity;
import android.os.Bundle;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.inputmethod.InputMethodManager;
import java.nio.charset.StandardCharsets;
import org.json.JSONObject;

/** Test-only. All accepted input must originate from the real system IME. */
public final class SystemImeActivity extends Activity {
    private static boolean created;
    private TerminalView terminal;
    private TerminalView.Binding owner, paused;
    private boolean foreground, readonly;
    private int bytes, events, resumes, pauses, stops;
    private final int[] inputCalls = new int[18];
    private String stage = "starting", lastReport = "";
    private static final byte[] EXPECTED = "ab ".getBytes(StandardCharsets.UTF_8);

    private void require(boolean condition, String name) {
        if (!condition) { stage = "FAIL-" + name; report(); throw new IllegalStateException(name); }
    }
    private void report() {
        if (terminal == null) return;
        try {
            InputMethodManager ime = getSystemService(InputMethodManager.class);
            WindowInsets insets = terminal.getRootWindowInsets();
            boolean visible = android.os.Build.VERSION.SDK_INT >= 30 && insets != null
                    && insets.isVisible(WindowInsets.Type.ime());
            String value = new JSONObject().put("stage", stage)
                    .put("focused", hasWindowFocus() && terminal.hasFocus())
                    .put("ime_active", ime.isActive(terminal)).put("accepting", ime.isAcceptingText())
                    .put("ime_visible", visible).put("events", events).put("bytes", bytes)
                    .put("resume", resumes).put("pause", pauses).put("stop", stops)
                    .put("readonly", readonly)
                    .put("composing_calls", inputCalls[0]).put("commit_calls", inputCalls[1])
                    .put("finish_calls", inputCalls[2]).put("key_calls", inputCalls[3])
                    .put("commit_retired_calls", inputCalls[4]).put("commit_invalid_calls", inputCalls[5])
                    .put("submit_context_calls", inputCalls[6]).put("empty_calls", inputCalls[7])
                    .put("native_rejected_calls", inputCalls[8]).put("sink_rejected_calls", inputCalls[9])
                    .put("accepted_calls", inputCalls[10]).put("editor_created_calls", inputCalls[11])
                    .put("editor_retired_calls", inputCalls[12]).put("close_calls", inputCalls[13])
                    .put("authorize_reset_calls", inputCalls[14]).put("hold_reset_calls", inputCalls[15])
                    .put("clear_reset_calls", inputCalls[16]).put("sink_reset_calls", inputCalls[17]).toString();
            if (!value.equals(lastReport)) {
                ProbeLaunch.write(this, "system-ime.tmp", value);
                if (!getFileStreamPath("system-ime.tmp").renameTo(getFileStreamPath("system-ime.json")))
                    throw new IllegalStateException("report-replace");
                lastReport = value;
            }
        } catch (org.json.JSONException invalid) { throw new IllegalStateException("report"); }
    }
    private void observe() {
        if (!foreground || isDestroyed()) return;
        if (owner == null && hasWindowFocus() && terminal.getWidth() > 0 && terminal.getHeight() > 0) {
            owner = terminal.attach(17, true, (binding, input) -> {
                require(binding == owner && foreground && !readonly, "authority");
                require(bytes + input.length <= EXPECTED.length, "extra-input");
                for (int i = 0; i < input.length; i++) require(input[i] == EXPECTED[bytes + i], "wrong-input");
                bytes += input.length;
                events++;
                if (bytes == EXPECTED.length) stage = "committed";
                report();
                return true;
            });
            require(owner != null, "attach");
            stage = "tap-editor";
        }
        report();
        terminal.postDelayed(this::observe, 100);
    }
    @Override public void onCreate(Bundle saved) {
        super.onCreate(saved);
        require(!created && saved == null, "recreated");
        created = true;
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        terminal = new TerminalView(this);
        terminal.inputObserver = kind -> {
            if (inputCalls[kind] < 10000) inputCalls[kind]++;
        };
        setContentView(terminal);
    }
    @Override public void onResume() {
        super.onResume();
        foreground = true;
        resumes++;
        terminal.lifecycle(true);
        if (owner != null) {
            require(stops > 0 && paused != null && bytes == EXPECTED.length, "missing-stop");
            require(terminal.resume(paused, false) != null && !terminal.onCheckIsTextEditor(), "readonly");
            readonly = true;
            stage = "returned-readonly";
        }
        terminal.postOnAnimation(this::observe);
    }
    @Override public void onWindowFocusChanged(boolean focused) { super.onWindowFocusChanged(focused); report(); }
    @Override public void onPause() {
        foreground = false;
        pauses++;
        paused = terminal.lifecycle(false);
        stage = "paused";
        report();
        super.onPause();
    }
    @Override public void onStop() { super.onStop(); stops++; stage = "stopped"; report(); }
    @Override public void onDestroy() { if (terminal != null) terminal.close(); super.onDestroy(); }
}
