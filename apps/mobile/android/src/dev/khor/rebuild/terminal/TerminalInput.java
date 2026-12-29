package dev.khor.rebuild.terminal;

import android.text.Editable;
import android.text.Selection;
import android.view.KeyEvent;
import android.view.inputmethod.BaseInputConnection;
import java.lang.ref.WeakReference;
import java.util.ArrayList;
import java.util.Iterator;

/** Pre-edit text lives only in this IME generation. Retiring it never commits. */
final class TerminalInput extends BaseInputConnection {
    /** One authorized editing scope, independent of candidate object identity. */
    static final class Generation {
        private boolean retired;
        private final ArrayList<WeakReference<TerminalInput>> connections = new ArrayList<>();

        void add(TerminalInput input) {
            if (retired) { input.retire(); return; }
            for (Iterator<WeakReference<TerminalInput>> i = connections.iterator(); i.hasNext();) {
                TerminalInput old = i.next().get();
                if (old == null || old.retired) i.remove();
            }
            connections.add(new WeakReference<>(input));
        }

        void retire() {
            retired = true; // Fence every callback before clearing any pre-edit.
            for (WeakReference<TerminalInput> reference : connections) {
                TerminalInput input = reference.get();
                if (input != null) input.retire();
            }
            connections.clear();
        }
    }

    private final TerminalView view;
    private final Generation generation;
    private boolean retired;

    TerminalInput(TerminalView view, Generation generation) {
        super(view, true);
        this.view = view;
        this.generation = generation;
        generation.add(this);
        view.observeInput(11);
    }

    boolean current(Generation expected) {
        return !retired && !generation.retired && generation == expected;
    }

    private boolean live() { return !retired && view.acceptsInput(this); }

    @Override public void closeConnection() {
        view.observeInput(13);
        retire();
        // Base closes by calling finishComposingText. Retire first so closing
        // an abandoned candidate can never commit its unfinished text.
        super.closeConnection();
    }

    void retire() {
        if (!retired) view.observeInput(12);
        retired = true;
        getEditable().clear();
    }

    @Override public boolean setComposingText(CharSequence text, int cursor) {
        view.observeInput(0);
        if (!live() || text == null || text.length() > 1024) return false;
        return super.setComposingText(text, cursor);
    }

    @Override public boolean commitText(CharSequence text, int cursor) {
        view.observeInput(1);
        if (retired) { view.observeInput(4); return false; }
        if (!live()) { view.observeInput(6); return false; }
        if (text == null || text.length() > 1024) { view.observeInput(5); return false; }
        // Capture before clearing: a caller may supply our own Editable.
        String committed = text.toString();
        Editable pending = getEditable();
        pending.clear();
        Selection.setSelection(pending, 0);
        return view.submit(this, committed);
    }

    @Override public boolean finishComposingText() {
        view.observeInput(2);
        if (!live()) return false;
        String remaining = getEditable().toString();
        return remaining.isEmpty() || commitText(remaining, 1);
    }

    @Override public boolean deleteSurroundingText(int before, int after) {
        if (!live()) return false;
        if (getEditable().length() > 0) return super.deleteSurroundingText(before, after);
        return before == 1 && after == 0 && view.submit(this, "\u007f");
    }

    @Override public boolean sendKeyEvent(KeyEvent event) {
        view.observeInput(3);
        if (!live()) return false;
        return event.getAction() == KeyEvent.ACTION_UP || key(event);
    }

    boolean key(KeyEvent event) {
        if (!live() || event.getAction() != KeyEvent.ACTION_DOWN) return false;
        switch (event.getKeyCode()) {
            case KeyEvent.KEYCODE_ENTER: return view.submit(this, "\r");
            case KeyEvent.KEYCODE_DEL: return deleteSurroundingText(1, 0);
            case KeyEvent.KEYCODE_TAB: return view.submit(this, "\t");
            case KeyEvent.KEYCODE_ESCAPE: return view.submit(this, "\033");
            default:
                int scalar = event.getUnicodeChar();
                return scalar > 0 && Character.isValidCodePoint(scalar)
                        && view.submit(this, new String(Character.toChars(scalar)));
        }
    }
}
