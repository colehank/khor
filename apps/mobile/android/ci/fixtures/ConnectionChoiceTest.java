package dev.khor.rebuild.terminal;

/** Pure local-choice controls only. No SDK, network, JNI, invitation or UI simulation. */
public final class ConnectionChoiceTest {
    private static void need(boolean value) { if (!value) throw new AssertionError("explicit connection choice violated"); }
    public static void main(String[] args) {
        for (String origin : new String[]{"https://relay.example", "https://relay.example/", "https://[2001:db8::1]:443", "https://relay.example:4443"}) {
            ConnectionChoice strict = ConnectionChoice.publicRelay(origin, false);
            ConnectionChoice automatic = ConnectionChoice.publicRelay(origin, true);
            need(strict != null && automatic != null);
            need(strict.origin.equals(origin) && automatic.origin.equals(origin));
            need(strict.mode == null && strict.bind.equals("relay") && strict.hint.equals("relay"));
            need("native_auto_direct_relay".equals(automatic.mode));
            need(automatic.bind.equals("native-auto") && automatic.hint.equals("native-auto"));
            // Reopening strict is a fresh explicit choice, not a sticky automatic default.
            need(ConnectionChoice.publicRelay(origin, false).mode == null);
        }
        for (String bad : new String[]{"relay", "native-auto", "127.0.0.1:1234", "http://127.0.0.1", "https://", "https://relay.example:", "https://relay.example:0", "https://relay.example:65536", "https://user:secret@relay.example/", "https://@relay.example/", "https://relay.example/?token=x", "https://relay.example/#x", "https://relay.example/path", "https://relay.example/../", "https://relay.example/%2e", "https://relay.example\\", "https://relay.example\n"}) {
            need(ConnectionChoice.publicRelay(bad, false) == null);
            need(ConnectionChoice.publicRelay(bad, true) == null);
        }
        need(ConnectionChoice.publicRelay(null, true) == null);
        System.out.println("connection choice: explicit native/strict modes and unsafe-origin refusal passed; no network exercised");
    }
}
