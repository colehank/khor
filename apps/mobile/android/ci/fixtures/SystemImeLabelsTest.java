package dev.khor.rebuild.terminal;

/** Public Android View exposes android.view.View, not its Java subclass name. */
public final class SystemImeLabelsTest {
    private static void require(boolean value, String message) {
        if (!value) throw new AssertionError(message);
    }

    public static void main(String[] arguments) {
        String key = "com.android.inputmethod.keyboard.Key";
        require(SystemImeLabels.matches("android.view.View", "终端", "editor"),
                "default View accessibility class rejected the owned editor");
        require(SystemImeLabels.matches("android.view.View", "终端", "editor-readonly"), "readonly editor");
        require(!SystemImeLabels.matches("dev.khor.rebuild.terminal.TerminalView", "终端", "editor"),
                "Java subclass name substituted for public accessibility class");
        require(!SystemImeLabels.matches("android.widget.Button", "终端", "editor"), "editor button accepted");
        require(!SystemImeLabels.matches("android.view.View", "other", "editor"), "other editor label accepted");
        require(!SystemImeLabels.matches("android.view.View", "a", "a"), "generic view accepted as IME key");
        require(!SystemImeLabels.matches("android.widget.Button", "a", "a"), "candidate button accepted");
        require(!SystemImeLabels.matches(key, "a", "editor"), "IME accepted as terminal");
        require(SystemImeLabels.matches(key, "a", "a"), "real a rejected");
        require(SystemImeLabels.matches(key, "b", "b"), "real b rejected");
        require(!SystemImeLabels.matches(key, "B", "b"), "different keyboard layout accepted");
        for (String label : new String[]{"Space", "spacebar", " "})
            require(SystemImeLabels.matches(key, label, "space"), "supported English space rejected");
        require(!SystemImeLabels.matches(key, "English (US)", "space"), "language guessed as space");
        require(!SystemImeLabels.matches(null, "a", "a"), "null provider accepted");
        require(!SystemImeLabels.matches(key, null, "a"), "null label accepted");
        require(!SystemImeLabels.matches(key, "other", "other"), "unknown request accepted");
        System.out.println("IME target labels: owned default View, Latin keys, and negative controls passed");
    }
}
