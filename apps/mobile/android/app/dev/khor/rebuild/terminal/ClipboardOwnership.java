package dev.khor.rebuild.terminal;

/** Ownership is descriptor-only; never inspect another app's clipboard body. */
final class ClipboardOwnership {
    static boolean matches(String token, long timestamp, String currentToken, long currentTimestamp) {
        return token != null && !token.isEmpty() && timestamp >= 0
                && timestamp == currentTimestamp && token.equals(currentToken);
    }
}
