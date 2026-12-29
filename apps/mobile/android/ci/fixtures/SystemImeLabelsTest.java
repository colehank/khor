package dev.khor.rebuild.terminal;

/** Actual public text-entry semantics survive a changed/obfuscated runtime class. */
public final class SystemImeLabelsTest {
    private static void require(boolean value, String message) {
        if (!value) throw new AssertionError(message);
    }

    public static void main(String[] arguments) {
        String key = "com.android.inputmethod.keyboard.Key";
        require(SystemImeLabels.matches("opaque.a", "a", "a", true, true),
                "public text entry key rejected because of its runtime class name");
        require(SystemImeLabels.matches("android.view.View", "终端", "editor", false, true), "owned editor");
        require(SystemImeLabels.matches("android.view.View", "终端", "editor-readonly", false, true), "readonly editor");
        require(!SystemImeLabels.matches("android.widget.Button", "终端", "editor", false, true), "editor button accepted");
        require(!SystemImeLabels.matches("android.view.View", "other", "editor", false, true), "other editor label accepted");
        require(!SystemImeLabels.matches("android.view.View", "a", "a", false, true), "generic clickable view accepted");
        require(!SystemImeLabels.matches("android.widget.Button", "a", "a", false, true), "candidate button accepted");
        require(!SystemImeLabels.matches(key, "a", "a", false, true), "class alone substituted for text-entry role");
        require(!SystemImeLabels.matches(key, "a", "a", true, false), "missing click action accepted");
        require(!SystemImeLabels.matches(key, "a", "editor", true, true), "IME accepted as terminal");
        require(SystemImeLabels.matches(key, "a", "a", true, true), "real a rejected");
        require(SystemImeLabels.matches("opaque.b", "b", "b", true, true), "public text-entry b rejected");
        require(!SystemImeLabels.matches(key, "B", "b", true, true), "different keyboard layout accepted");
        for (String label : new String[]{"Space", "spacebar", " "})
            require(SystemImeLabels.matches("opaque.c", label, "space", true, true), "supported English space rejected");
        require(!SystemImeLabels.matches(key, "English (US)", "space", true, true), "language guessed as space");
        require(!SystemImeLabels.matches(null, "a", "a", true, true), "null provider accepted");
        require(!SystemImeLabels.matches(key, null, "a", true, true), "null label accepted");
        require(!SystemImeLabels.matches(key, "other", "other", true, true), "unknown request accepted");
        System.out.println("IME target labels: public text-entry role, click action, owned editor, and negative controls passed");
    }
}
