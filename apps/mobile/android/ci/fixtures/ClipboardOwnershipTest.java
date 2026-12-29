package dev.khor.rebuild.terminal;
public final class ClipboardOwnershipTest {
    public static void main(String[] args) {
        if (!ClipboardOwnership.matches("synthetic-a", 10, "synthetic-a", 10)
                || ClipboardOwnership.matches("synthetic-a", 10, "synthetic-b", 10)
                || ClipboardOwnership.matches("synthetic-a", 10, null, 10)
                || ClipboardOwnership.matches("synthetic-a", 10, "synthetic-a", 11)
                || ClipboardOwnership.matches("synthetic-a", -1, "synthetic-a", -1))
            throw new AssertionError("clipboard ownership mismatch");
    }
}
