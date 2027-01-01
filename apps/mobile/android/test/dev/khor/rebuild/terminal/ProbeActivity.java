package dev.khor.rebuild.terminal;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Rect;
import android.os.SystemClock;
import android.os.Bundle;
import android.view.MotionEvent;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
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
    private static final Object PRE_BIND_CONFIG_CHANGE = new Object();
    private static int preBindRestarts;
    private boolean started, waiting;
    private boolean scrolled, pauseVerified, stopped, complete;

    private int resumes, pauses, stops, frames, down, move, up, cancel;
    private int orderingBoundaries;
    private boolean foreground, armed, rangeChecked, changed;
    private final Rect viewport = new Rect();
    private long stableSince;
    private int contentFrame;

    private void phase(String name) {
        summary();
        write("phase", name);
    }

    private void summary() {
        write("summary", "focus=" + (hasWindowFocus() ? 1 : 0)
                + " frames=" + frames + " width=" + viewport.width() + " height=" + viewport.height()
                + " range=" + (rangeChecked ? 1 : 0) + " changed=" + (changed ? 1 : 0)
                + " down=" + down + " move=" + move + " up=" + up + " cancel=" + cancel
                + " resume=" + resumes + " pause=" + pauses + " stop=" + stops);
    }

    private void write(String file, String name) {
        ProbeLaunch.write(this, file, name);
    }

    @Override protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        ProbeLaunch.record(this, intent, "intent", false);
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

    private boolean matchesFrame(Bitmap expected) {
        Bitmap frame = draw();
        try { return expected.sameAs(frame); }
        finally { frame.recycle(); }
    }

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        ProbeLaunch.record(this, getIntent(), "create", state != null);
        // The first boot of a new AVD can relaunch its initial window while
        // configuration settles. Accept only the framework's retained token
        // from before any terminal or input assertion. Once begin() runs the
        // exact same Activity must handle swipe, HOME and re-entry.
        if (created || getFileStreamPath("phase").exists()) {
            if (!created || getLastNonConfigurationInstance() != PRE_BIND_CONFIG_CHANGE) {
                // Do not overwrite the original instance's window counters.
                write("phase", created ? "FAIL-recreated" : "FAIL-restarted");
                finish();
                return;
            }
            preBindRestarts++;
        }
        created = true;
        phase("create");
        terminal = new TerminalView(this);
        setContentView(terminal);
        terminal.post(() -> terminal.getViewTreeObserver().addOnDrawListener(() -> frames++));
    }

    @Override public Object onRetainNonConfigurationInstance() {
        return terminal != null && !started && isChangingConfigurations()
                ? PRE_BIND_CONFIG_CHANGE : null;
    }

    @Override public void onResume() {
        super.onResume();
        if (terminal == null) return;
        write("lifecycle", "resume-enter");
        terminal.lifecycle(true);
        foreground = true;
        resumes++;
        stableSince = 0;
        summary();
        if (complete) return;
        if (owner == null) {
            terminal.postOnAnimation(this::awaitFrame);
        } else if (paused != null) {
            terminal.post(this::verifyResumption);
        }
    }

    @Override public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        stableSince = 0;
        if (terminal != null) {
            if (!focused && !started) {
                waiting = false;
                write("ready", "-");
            }
            summary();
        }
    }

    // onLayout alone runs before the launch surface has given us input focus.
    // Wait for a real window draw and stable, unobscured screen coordinates.
    private void awaitFrame() {
        if (!foreground || complete || armed || isDestroyed()) return;
        Rect bounds = new Rect();
        boolean ready = hasWindowFocus() && terminal.isShown() && terminal.isAttachedToWindow()
                && terminal.isLaidOut() && frames > 0 && terminal.getLocalVisibleRect(bounds)
                && bounds.width() > 100 && bounds.height() > 300;
        if (ready) {
            int[] location = new int[2];
            terminal.getLocationOnScreen(location);
            bounds.offset(location[0], location[1]);
            long now = SystemClock.uptimeMillis();
            if (stableSince == 0 || !viewport.equals(bounds)) {
                stableSince = now;
                viewport.set(bounds);
                summary();
            } else if (now - stableSince >= 500) {
                if (owner == null) {
                    // A first-boot overlay change can recreate the Activity
                    // without changing any screen coordinates or qualifiers.
                    // Bind only the exact instance that completed the AVD barrier.
                    String generation = Integer.toString(preBindRestarts + 1);
                    if (!waiting) {
                        waiting = true;
                        // Android 16 exposes the asset sequence only in
                        // Configuration's diagnostic string. Never persist
                        // that string, and use 0 when its optional tag is absent.
                        java.util.regex.Matcher assets = java.util.regex.Pattern
                                .compile(" as[.]([0-9]+)").matcher(getResources().getConfiguration().toString());
                        write("assets", assets.find() ? assets.group(1) : "0");
                        write("ready", generation);
                        phase("waiting");
                    }
                    if (!getFileStreamPath("arm").exists()) {
                        terminal.postDelayed(this::awaitFrame, 120);
                        return;
                    }
                    check(generation.equals(ProbeLaunch.read(this, "arm")), "late-configuration");
                    begin();
                    stableSince = now;
                    contentFrame = frames;
                } else if (frames >= contentFrame + 2) {
                    int x = bounds.centerX();
                    int from = bounds.top + bounds.height() / 4;
                    int to = bounds.bottom - bounds.height() / 4;
                    check(x > 0 && from > 0 && to > from, "coordinates");
                    check(matchesFrame(visible), "ready-frame");
                    write("gesture", x + " " + from + " " + to);
                    armed = true;
                    phase("swipe");
                    return;
                }
            }
        } else stableSince = 0;
        terminal.postInvalidateOnAnimation();
        terminal.postOnAnimation(this::awaitFrame);
    }

    /** A candidate InputConnection is not a new business authorization. */
    private void inputConnectionGenerationControls() {
        phase("ic-scope");
        TerminalView view = new TerminalView(this);
        ArrayList<byte[]> delivered = new ArrayList<>();
        TerminalView.Binding[] ticket = new TerminalView.Binding[1];
        try {
            view.lifecycle(true);
            ticket[0] = view.attach(71, true, (binding, bytes) -> binding == ticket[0] && delivered.add(bytes));
            check(ticket[0] != null, "ic-attach");
            check(view.receive(ticket[0], "\033[?1003h\033[?1006h".getBytes(StandardCharsets.US_ASCII)), "tap-track");
            for (int action : new int[]{MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP}) {
                MotionEvent tap = MotionEvent.obtain(0, 0, action, 1f, 1f, 0);
                try { check(view.onTouchEvent(tap), "tap-event"); }
                finally { tap.recycle(); }
            }
            check(delivered.size() == 1 && Arrays.equals(delivered.remove(0),
                    "\033[<0;1;1M\033[<0;1;1m".getBytes(StandardCharsets.US_ASCII)), "tap-bytes");
            check(view.receive(ticket[0], "\033[?1003l\033[?1006l".getBytes(StandardCharsets.US_ASCII)), "tap-reset");
            InputConnection served = view.onCreateInputConnection(new EditorInfo());
            InputConnection candidate = view.onCreateInputConnection(new EditorInfo());
            check(served != null && candidate != null && served != candidate, "ic-candidates");
            // The second query may be abandoned by IMM. It must not retire
            // the first object which the actual keyboard can still be using.
            check(served.setComposingText("pending", 1) && delivered.isEmpty()
                    && served.commitText("a", 1) && served.finishComposingText()
                    && delivered.size() == 1 && Arrays.equals(delivered.get(0), new byte[]{97}),
                    "ic-original-delivery");
            check(candidate.setComposingText("discarded", 1), "ic-preedit");
            candidate.closeConnection();
            check(delivered.size() == 1 && !candidate.commitText("x", 1)
                    && !candidate.finishComposingText() && served.commitText("b", 1)
                    && delivered.size() == 2 && Arrays.equals(delivered.get(1), new byte[]{98}),
                    "ic-close-no-commit");
            InputConnection auxiliary = view.onCreateInputConnection(new EditorInfo());
            check(served.setComposingText("old-a", 1) && auxiliary.setComposingText("old-b", 1),
                    "ic-two-preedits");
            check(view.hold(ticket[0]) && !served.commitText("x", 1) && !auxiliary.commitText("x", 1)
                    && ((android.view.inputmethod.BaseInputConnection)served).getEditable().length() == 0
                    && ((android.view.inputmethod.BaseInputConnection)auxiliary).getEditable().length() == 0
                    && delivered.size() == 2, "ic-whole-retired");
            ticket[0] = view.attach(72, true, (binding, bytes) -> binding == ticket[0] && delivered.add(bytes));
            check(ticket[0] != null && !served.commitText("x", 1) && !auxiliary.finishComposingText(),
                    "ic-no-revival");
            InputConnection fresh = view.onCreateInputConnection(new EditorInfo());
            check(fresh.setComposingText("c", 1)
                    && fresh.commitText(((android.view.inputmethod.BaseInputConnection)fresh).getEditable(), 1)
                    && fresh.finishComposingText() && delivered.size() == 3
                    && Arrays.equals(delivered.get(2), new byte[]{99}), "ic-alias-once");
            view.revoke(ticket[0]);
            check(!fresh.commitText("x", 1) && !fresh.finishComposingText()
                    && delivered.size() == 3 && view.onCreateInputConnection(new EditorInfo()) == null,
                    "ic-revoke");
        } finally { view.close(); }
    }

    /** Read back the native View, including JNI channel order and image removal. */
    private void imagePixels() {
        Bitmap before = draw();
        try {
            String png = "\033_Ga=T,t=d,f=100,i=23001,c=6,r=1,q=2,C=1;"
                    + "iVBORw0KGgoAAAANSUhEUgAAAAYAAAABCAIAAAByq0inAAAAEElEQVR4nGP4z8AARAxIFAA42gX7AwcIlwAAAABJRU5ErkJggg==\033\\";
            check(terminal.receive(owner, png.getBytes(StandardCharsets.US_ASCII)), "kitty-feed");
            Bitmap frame = draw();
            try {
                int[] expected = {0xffff0000, 0xff00ff00, 0xff0000ff};
                int next = 0;
                for (int x = 0; x < frame.getWidth() && next < expected.length; x++) {
                    if (frame.getPixel(x, 2) == expected[next]) next++;
                }
                check(next == expected.length, "kitty-channel-order");
            } finally { frame.recycle(); }
            byte[] delete = "\033_Ga=d,d=I,i=23001,q=2;\033\\".getBytes(StandardCharsets.US_ASCII);
            check(terminal.receive(owner, delete) && matchesFrame(before) && input.isEmpty(),
                    "kitty-delete");
        } finally { before.recycle(); }
    }

    private void begin() {
        started = true;
        phase("binding");
        blank = draw();
        owner = terminal.attach(1, true, new TerminalView.InputSink() {
            @Override public boolean enqueue(TerminalView.Binding ticket, byte[] bytes) {
                return ticket == owner && input.add(bytes);
            }
            @Override public void boundary(TerminalView.Binding ticket) { orderingBoundaries++; }
        });
        check(owner != null, "attach");
        imagePixels();
        inputConnectionGenerationControls();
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
        // Prove that the native viewport really has history, then restore
        // bottom. This is a prerequisite, never the gesture assertion itself.
        check(terminal.scrollViewport(owner, -3), "range-scroll");
        Bitmap previous = draw();
        check(!visible.sameAs(previous) && !blank.sameAs(previous), "no-history");
        previous.recycle();
        check(terminal.scrollViewport(owner, 0) && matchesFrame(visible), "range-reset");
        rangeChecked = true;
    }

    @Override public boolean dispatchTouchEvent(MotionEvent event) {
        int action = event.getActionMasked();
        if (armed && !scrolled) {
            if (action == MotionEvent.ACTION_DOWN) down++;
            if (action == MotionEvent.ACTION_MOVE) move++;
            if (action == MotionEvent.ACTION_UP) up++;
            if (action == MotionEvent.ACTION_CANCEL) cancel++;
            if (action != MotionEvent.ACTION_MOVE || move == 1) summary();
        }
        boolean result = super.dispatchTouchEvent(event);
        if (armed && !scrolled && visible != null && action == MotionEvent.ACTION_UP) {
            Bitmap after = draw();
            changed = !visible.sameAs(after) && !blank.sameAs(after);
            check(down == 1 && move > 0 && up == 1 && cancel == 0, "gesture");
            check(changed, "scrollback");
            check(terminal.hold(owner) && !stale.commitText("x", 1)
                    && !terminal.receive(owner, new byte[]{65}) && input.size() == 1
                    && matchesFrame(after), "transient");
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
        write("lifecycle", "pause-enter");
        foreground = false;
        pauses++;
        summary();
        write("lifecycle", "suspend-begin");
        paused = terminal.lifecycle(false);
        write("lifecycle", "suspend-complete");
        if (scrolled && !complete) {
            check(paused != null && !stale.commitText("x", 1) && input.size() == 1, "stale-ime");
            write("lifecycle", "hidden-begin");
            check(!terminal.receive(owner, new byte[]{65}) && matchesFrame(blank), "hidden");
            write("lifecycle", "hidden-complete");
            pauseVerified = true;
        }
        super.onPause();
        write("lifecycle", "pause-exit");
    }

    @Override protected void onStop() {
        if (terminal != null) write("lifecycle", "stop-enter");
        super.onStop();
        if (terminal == null) return;
        stops++;
        summary();
        if (pauseVerified && !complete) {
            stopped = true;
            phase("stopped");
        }
        write("lifecycle", "stop-exit");
    }

    private void verifyResumption() {
        check(pauseVerified && stopped && resumes >= 2, "incomplete-pause");
        phase("verify");
        check(terminal.onCreateInputConnection(new EditorInfo()) == null, "no-autowrite");
        check(terminal.resume(owner, true) == null, "stale-grant");
        TerminalView.Binding reader = terminal.resume(paused, false);
        check(reader != null && terminal.onCreateInputConnection(new EditorInfo()) == null, "readonly");
        int boundaries = orderingBoundaries;
        check(!stale.commitText("x", 1) && !terminal.receive(owner, new byte[]{65}), "late-callback");
        check(orderingBoundaries == boundaries, "late-boundary");
        check(terminal.receive(reader, new byte[]{66}) && !matchesFrame(blank), "reader-output");
        terminal.revoke(reader);
        boundaries = orderingBoundaries;
        check(!terminal.receive(reader, new byte[]{67}) && matchesFrame(blank) && input.size() == 1, "revoke");
        check(orderingBoundaries == boundaries, "revoked-boundary");
        complete = true;
        owner = paused = null;
        blank.recycle();
        phase("passed");
    }

    @Override protected void onDestroy() {
        if (terminal != null) {
            summary();
            write("destroy", "configuration=" + (isChangingConfigurations() ? 1 : 0)
                    + " mask=" + Integer.toHexString(getChangingConfigurations())
                    + " started=" + (started ? 1 : 0) + " prebind=" + preBindRestarts);
            terminal.close();
        }
        super.onDestroy();
    }
}
