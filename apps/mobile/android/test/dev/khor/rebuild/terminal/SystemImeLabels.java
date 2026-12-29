package dev.khor.rebuild.terminal;

/** Test-only class/label contract, independent of Android SDK or live nodes. */
final class SystemImeLabels {
    private SystemImeLabels() {}

    static boolean provider(CharSequence value, String request, boolean textEntryKey, boolean clickAction) {
        if (value == null || request == null) return false;
        if (request.equals("editor") || request.equals("editor-readonly"))
            // TerminalView inherits View.getAccessibilityClassName() unchanged.
            // Its owning package/window and unique fixed description are
            // separately pinned by the observer; this is not an IME key rule.
            return "android.view.View".contentEquals(value);
        return (request.equals("a") || request.equals("b") || request.equals("space")) &&
                "com.android.inputmethod.keyboard.Key".contentEquals(value) && textEntryKey && clickAction;
    }

    static boolean matches(CharSequence type, CharSequence description, String request,
                           boolean textEntryKey, boolean clickAction) {
        if (!provider(type, request, textEntryKey, clickAction) || description == null) return false;
        String value = description.toString();
        if (request.equals("editor") || request.equals("editor-readonly")) return value.equals("终端");
        if (request.equals("space")) return value.equalsIgnoreCase("space") ||
                value.equalsIgnoreCase("spacebar") || value.equals(" ");
        return value.equals(request);
    }
}
