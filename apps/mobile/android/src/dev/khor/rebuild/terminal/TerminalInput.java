package dev.khor.rebuild.terminal;

import android.text.Editable;
import android.text.Selection;
import android.view.KeyEvent;
import android.view.inputmethod.BaseInputConnection;

/** Pre-edit text lives only in this IME generation. Retiring it never commits. */
final class TerminalInput extends BaseInputConnection {
    private final TerminalView view;
    private boolean retired;

    TerminalInput(TerminalView view) {
        super(view, true);
        this.view = view;
        view.observeInput(11);
    }

    void retire() {
        if (!retired) view.observeInput(12);
        retired = true;
        getEditable().clear();
    }

    @Override public boolean setComposingText(CharSequence text, int cursor) {
        view.observeInput(0);
        if (retired || text == null || text.length() > 1024) return false;
        return super.setComposingText(text, cursor);
    }

    @Override public boolean commitText(CharSequence text, int cursor) {
        view.observeInput(1);
        if (retired) { view.observeInput(4); return false; }
        if (text == null) { view.observeInput(5); return false; }
        Editable pending = getEditable();
        pending.clear();
        Selection.setSelection(pending, 0);
        return view.submit(this, text.toString());
    }

    @Override public boolean finishComposingText() {
        view.observeInput(2);
        if (retired) return false;
        String remaining = getEditable().toString();
        return remaining.isEmpty() || commitText(remaining, 1);
    }

    @Override public boolean deleteSurroundingText(int before, int after) {
        if (retired) return false;
        if (getEditable().length() > 0) return super.deleteSurroundingText(before, after);
        return before == 1 && after == 0 && view.submit(this, "\u007f");
    }

    @Override public boolean sendKeyEvent(KeyEvent event) {
        view.observeInput(3);
        if (retired) return false;
        return event.getAction() == KeyEvent.ACTION_UP || key(event);
    }

    boolean key(KeyEvent event) {
        if (retired || event.getAction() != KeyEvent.ACTION_DOWN) return false;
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
