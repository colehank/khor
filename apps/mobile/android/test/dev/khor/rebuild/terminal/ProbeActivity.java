package dev.khor.rebuild.terminal;

import android.app.Activity;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.os.Bundle;
import android.view.MotionEvent;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;

/** Synthetic input only. No network permission or user store is present. */
public final class ProbeActivity extends Activity {
    private TerminalView terminal;
    private TerminalView.Binding owner, paused;
    private final ArrayList<byte[]> input = new ArrayList<>();
    private InputConnection stale;
    private Bitmap blank, visible;
    private static boolean created;
    private boolean started, scrolled, pauseVerified, stopped, complete;

    private void phase(String name) {
        try (FileOutputStream stream = openFileOutput("phase", MODE_PRIVATE)) {
            stream.write(name.getBytes(StandardCharsets.US_ASCII));
        } catch (IOException failure) {
            throw new IllegalStateException("cannot write test stage");
        }
    }

    private void check(boolean condition, String stage) {
        if (!condition) {
            phase("FAIL-" + stage);
            throw new IllegalStateException("terminal check " + stage);
        }
    }

    private Bitmap draw() {
        Bitmap bitmap = Bitmap.createBitmap(terminal.getWidth(), terminal.getHeight(), Bitmap.Config.ARGB_8888);
        terminal.draw(new Canvas(bitmap));
        return bitmap;
    }

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        // A new Activity or process must never reset the run to "swipe"
        // or satisfy the stale-callback assertions with a fresh terminal.
        if (getFileStreamPath("phase").exists()) {
            phase(created ? "FAIL-recreated" : "FAIL-restarted");
            finish();
            return;
        }
        created = true;
        phase("create");
        terminal = new TerminalView(this);
        setContentView(terminal);
    }

    @Override public void onResume() {
        super.onResume();
        if (terminal == null) return;
        terminal.lifecycle(true);
        if (complete) return;
        if (!started) {
            started = true;
            terminal.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> {
                if (owner == null && !complete && r > l && b > t) begin();
            });
            if (terminal.isLaidOut()) begin();
        } else if (paused != null) {
            terminal.post(this::verifyResumption);
        }
    }

    private void begin() {
        phase("binding");
        blank = draw();
        owner = terminal.attach(1, true, (ticket, bytes) -> ticket == owner && input.add(bytes));
        check(owner != null, "attach");
        phase("ime");
        stale = terminal.onCreateInputConnection(new EditorInfo());
        check(stale != null && stale.setComposingText("zhong", 1)
                && stale.setComposingText("中文", 1) && input.isEmpty(), "preedit");
        check(stale.commitText("中文", 1) && stale.finishComposingText(), "commit");
        check(input.size() == 1 && Arrays.equals(input.get(0), "中文".getBytes(StandardCharsets.UTF_8)), "utf8");
        check(!stale.commitText(new String(new char[1025]), 1) && input.size() == 1, "bound");
        check(stale.setComposingText("pending", 1), "pending");
        phase("render");
        StringBuilder output = new StringBuilder();
        for (int i = 0; i < 320; i++)
            output.append("\033[1;32mKhor\033[0m 终端 ").append(i).append("\r\n");
        check(terminal.receive(owner, output.toString().getBytes(StandardCharsets.UTF_8)), "output");
        visible = draw();
        check(!blank.sameAs(visible), "draw");
        phase("swipe");
    }

    @Override public boolean dispatchTouchEvent(MotionEvent event) {
        boolean result = super.dispatchTouchEvent(event);
        if (!scrolled && visible != null && event.getActionMasked() == MotionEvent.ACTION_UP) {
            Bitmap after = draw();
            check(!visible.sameAs(after) && !blank.sameAs(after), "scrollback");
            check(terminal.hold(owner) && !stale.commitText("x", 1)
                    && !terminal.receive(owner, new byte[]{65}) && input.size() == 1
                    && after.sameAs(draw()), "transient");
            after.recycle();
            visible.recycle();
            visible = null;
            scrolled = true;
            phase("scrolled");
        }
        return result;
    }

    @Override protected void onPause() {
        if (terminal == null) { super.onPause(); return; }
        paused = terminal.lifecycle(false);
        if (scrolled && !complete) {
            check(paused != null && !stale.commitText("x", 1) && input.size() == 1, "stale-ime");
            check(!terminal.receive(owner, new byte[]{65}) && blank.sameAs(draw()), "hidden");
            pauseVerified = true;
        }
        super.onPause();
    }

    @Override protected void onStop() {
        super.onStop();
        if (pauseVerified && !complete) {
            stopped = true;
            phase("stopped");
        }
    }

    private void verifyResumption() {
        check(pauseVerified && stopped, "incomplete-pause");
        phase("verify");
        check(terminal.onCreateInputConnection(new EditorInfo()) == null, "no-autowrite");
        check(terminal.resume(owner, true) == null, "stale-grant");
        TerminalView.Binding reader = terminal.resume(paused, false);
        check(reader != null && terminal.onCreateInputConnection(new EditorInfo()) == null, "readonly");
        check(!stale.commitText("x", 1) && !terminal.receive(owner, new byte[]{65}), "late-callback");
        check(terminal.receive(reader, new byte[]{66}) && !blank.sameAs(draw()), "reader-output");
        terminal.revoke(reader);
        check(!terminal.receive(reader, new byte[]{67}) && blank.sameAs(draw()) && input.size() == 1, "revoke");
        complete = true;
        owner = paused = null;
        blank.recycle();
        phase("passed");
    }

    @Override protected void onDestroy() {
        if (terminal != null) terminal.close();
        super.onDestroy();
    }
}
