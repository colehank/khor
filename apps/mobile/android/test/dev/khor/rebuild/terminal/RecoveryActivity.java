package dev.khor.rebuild.terminal;

import android.app.Activity;
import android.content.pm.ActivityInfo;
import android.content.res.Configuration;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.os.Bundle;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;

/** Separate tests for framework recreation and a real force-stop. No network access. */
public final class RecoveryActivity extends Activity {
    private static final class Retired {
        final int orientation;
        final TerminalView.Binding binding;
        final InputConnection ime;
        boolean hidden, destroyed;

        Retired(int orientation, TerminalView.Binding binding, InputConnection ime) {
            this.orientation = orientation;
            this.binding = binding;
            this.ime = ime;
        }
    }

    private TerminalView terminal;
    private Retired retiring, previous;
    private boolean cold, checked;

    private void phase(String state) { ProbeLaunch.write(this, "phase", state); }

    private void require(boolean ok, String stage) {
        if (!ok) {
            phase("FAIL-" + stage);
            throw new IllegalStateException(stage);
        }
    }

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        cold = getIntent().getBooleanExtra("cold", false);
        boolean changed = ProbeLaunch.record(this, getIntent(), cold ? "cold" : "rotate", state != null);
        String phase = ProbeLaunch.read(this, "phase");
        previous = (Retired)getLastNonConfigurationInstance();
        if (cold) {
            require(changed && previous == null && phase.equals("rotated"), "cold-process");
        } else if (previous == null) {
            require(!changed && phase.equals("passed"), "rotation-start");
        } else {
            require(!changed && previous.hidden && previous.destroyed && phase.equals("rotating")
                    && previous.orientation != getResources().getConfiguration().orientation, "rotation");
        }
        terminal = new TerminalView(this);
        setContentView(terminal);
    }

    @Override public void onResume() {
        super.onResume();
        terminal.lifecycle(true);
        if (!checked) terminal.postOnAnimation(this::verify);
    }

    private Bitmap draw() {
        Bitmap frame = Bitmap.createBitmap(terminal.getWidth(), terminal.getHeight(), Bitmap.Config.ARGB_8888);
        terminal.draw(new Canvas(frame));
        return frame;
    }

    private void verify() {
        if (checked || isDestroyed()) return;
        if (!hasWindowFocus() || !terminal.isLaidOut() || !terminal.isShown()) {
            terminal.postOnAnimation(this::verify);
            return;
        }
        checked = true;
        require(!terminal.onCheckIsTextEditor() && terminal.onCreateInputConnection(new EditorInfo()) == null
                && !terminal.receive(null, new byte[]{65}), "fresh-unauthorized");
        if (previous != null) {
            require(!previous.ime.commitText("x", 1) && terminal.resume(previous.binding, true) == null
                    && !terminal.receive(previous.binding, new byte[]{65}), "stale-rotation");
        }
        Bitmap blank = draw();
        // Grant explicitly, including after a process change. Only the
        // synthetic fixture can grant control and the cold reader gets none.
        TerminalView.Binding granted = terminal.attach(2, !cold, (ticket, input) -> {
            require(false, "unexpected-write");
            return false;
        });
        require(granted != null && terminal.receive(granted, new byte[]{66}), "fresh-grant");
        Bitmap visible = draw();
        require(!blank.sameAs(visible), "fresh-render");
        visible.recycle();
        InputConnection ime = terminal.onCreateInputConnection(new EditorInfo());
        if (cold) {
            require(ime == null, "cold-readonly");
            terminal.revoke(granted);
            Bitmap cleared = draw();
            require(blank.sameAs(cleared) && !terminal.receive(granted, new byte[]{67}), "cold-revoke");
            cleared.recycle();
            phase("cold");
        } else {
            require(ime != null && ime.setComposingText("pending", 1), "armed");
            if (previous == null) {
                int orientation = getResources().getConfiguration().orientation;
                retiring = new Retired(orientation, granted, ime);
                phase("rotating");
                setRequestedOrientation(orientation == Configuration.ORIENTATION_PORTRAIT
                        ? ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE : ActivityInfo.SCREEN_ORIENTATION_PORTRAIT);
            } else {
                require(!previous.ime.commitText("x", 1)
                        && !terminal.receive(previous.binding, new byte[]{65}), "stale-regrant");
                previous = null;
                phase("rotated");
            }
        }
        blank.recycle();
    }

    @Override protected void onPause() {
        terminal.lifecycle(false);
        if (retiring != null) {
            require(!retiring.ime.commitText("x", 1)
                    && !terminal.receive(retiring.binding, new byte[]{65}), "rotation-pause");
            retiring.hidden = true;
        }
        super.onPause();
    }

    @Override public Object onRetainNonConfigurationInstance() {
        return isChangingConfigurations() ? retiring : null;
    }

    @Override protected void onDestroy() {
        terminal.close();
        if (retiring != null) retiring.destroyed = true;
        super.onDestroy();
    }
}
