package dev.khor.rebuild.terminal;

import android.os.Looper;
import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** One worker thread per view. No blocking calls on the UI thread. */
final class MobileClient implements AutoCloseable {
    static { System.loadLibrary("khor_terminal"); }
    static final int REFUSED = -1, STALE = -2, BUSY = -3, REVOKED = -5, PENDING = -6, OFFLINE = -7, STALE_TASK = -8, FILE_DENIED = -9;
    static native long epoch();
    static native void invalidate();
    static native void networkChanged();
    private static native int release(long handle);
    private static native int exchange(int op, long handle, long route, byte[] request,
                                       byte[] response, long[] metadata);

    static final class Failure extends IOException {
        final int code;
        Failure(int code) {
            super("transport state " + code);
            this.code = code;
        }
    }

    private final Thread owner = Thread.currentThread();
    private final byte[] buffer = new byte[128 * 1024];
    private final File store;
    private long handle, route, pending;
    private boolean closed;

    MobileClient(File directory) {
        store = new File(directory, "device");
        checkThread();
    }

    private void checkThread() {
        if (Thread.currentThread() != owner || Looper.myLooper() == Looper.getMainLooper())
            throw new IllegalStateException("transport worker required");
    }

    private JSONObject request(int lane, JSONObject packet) throws IOException, JSONException {
        checkThread();
        if (closed || (lane == 3 && handle == 0) || (lane == 2 && handle != 0))
            throw new Failure(STALE);
        byte[] body = packet.toString().getBytes(StandardCharsets.UTF_8);
        long[] meta = new long[3];
        try {
            int size = exchange(lane, handle, route, body, buffer, meta);
            if (lane == 3 && meta[0] == handle && meta[1] != 0) {
                // The route may change even when a transition fails. No
                // subsequent callback is allowed to address the old route.
                route = meta[1];
                pending = meta[2];
            }
            if (size < 0) {
                if (lane == 3 && (size == REVOKED || size == STALE_TASK)) close();
                throw new Failure(size);
            }
            if (lane == 2) {
                handle = meta[0];
                route = meta[1];
                if (handle == 0 || route == 0) {
                    close();
                    throw new Failure(STALE);
                }
                return new JSONObject();
            }
            if (lane == 3) {
                if (meta[0] != handle || meta[1] == 0) throw new Failure(STALE);
                route = meta[1];
            }
            return new JSONObject(new String(buffer, 0, size, StandardCharsets.UTF_8));
        } finally {
            Arrays.fill(body, (byte)0);
            Arrays.fill(buffer, (byte)0);
        }
    }

    private JSONObject base() throws JSONException {
        return new JSONObject().put("version", 1).put("store", store.getAbsolutePath());
    }

    JSONObject directory(JSONObject action) throws IOException, JSONException {
        return directory(action, null);
    }

    JSONObject directory(JSONObject action, String publicRelay) throws IOException, JSONException {
        return directory(action, publicRelay, null);
    }

    JSONObject directory(JSONObject action, String publicRelay, String publicRelayMode) throws IOException, JSONException {
        return request(0, base().put("action", action).putOpt("public_relay", publicRelay)
                .putOpt("public_relay_mode", publicRelayMode));
    }

    private JSONObject launch(JSONObject selection, long lifecycle, String publicRelay, String publicRelayMode) throws JSONException {
        return base().put("selection", selection).put("epoch", lifecycle)
                .put("network", new File(store, "network.json").isFile())
                .putOpt("public_relay", publicRelay).putOpt("public_relay_mode", publicRelayMode);
    }

    JSONObject task(JSONObject selection, long lifecycle, JSONObject action) throws IOException, JSONException {
        return task(selection, lifecycle, action, null);
    }

    JSONObject task(JSONObject selection, long lifecycle, JSONObject action, String publicRelay)
            throws IOException, JSONException {
        return task(selection, lifecycle, action, publicRelay, null);
    }

    JSONObject task(JSONObject selection, long lifecycle, JSONObject action, String publicRelay, String publicRelayMode)
            throws IOException, JSONException {
        return request(1, new JSONObject().put("launch", launch(selection, lifecycle, publicRelay, publicRelayMode))
                .put("action", action));
    }

    long open(JSONObject selection, long lifecycle) throws IOException, JSONException {
        return open(selection, lifecycle, null);
    }

    long open(JSONObject selection, long lifecycle, String publicRelay) throws IOException, JSONException {
        return open(selection, lifecycle, publicRelay, null);
    }

    long open(JSONObject selection, long lifecycle, String publicRelay, String publicRelayMode) throws IOException, JSONException {
        request(2, launch(selection, lifecycle, publicRelay, publicRelayMode));
        return handle;
    }

    private JSONObject act(String op) throws JSONException {
        return new JSONObject().put("op", op);
    }

    JSONObject read(long cursor) throws IOException, JSONException {
        return request(3, act("read").put("cursor", cursor)).getJSONObject("value");
    }

    JSONObject file(long offset) throws IOException, JSONException {
        return request(3, act("file").put("offset", offset)).getJSONObject("value");
    }

    boolean input(byte[] bytes) throws IOException, JSONException {
        checkThread();
        if (pending != 0) throw new Failure(PENDING);
        if (bytes.length == 0 || bytes.length > 1024) throw new Failure(REFUSED);
        JSONArray values = new JSONArray();
        for (byte b : bytes) values.put(b & 255);
        try {
            boolean delivered = request(3, act("input").put("bytes", values)).getBoolean("delivered");
            if (delivered != (pending == 0)) {
                close();
                throw new Failure(STALE);
            }
            return delivered;
        } catch (JSONException malformed) {
            close();
            throw malformed;
        } catch (Failure failure) {
            if (failure.code == PENDING && pending != 0) return false;
            throw failure;
        }
    }

    boolean receipt() throws IOException, JSONException {
        checkThread();
        if (pending <= 0) throw new Failure(PENDING);
        long original = pending;
        try {
            JSONObject result = request(3, act("receipt").put("request", original));
            if (result.getLong("request") != original || result.getBoolean("delivered") != (pending == 0)) {
                close();
                throw new Failure(STALE);
            }
            return pending == 0;
        } catch (JSONException malformed) {
            close();
            throw malformed;
        } catch (Failure error) {
            if (error.code == PENDING && pending == original) return false;
            throw error;
        }
    }

    boolean awaiting() {
        checkThread();
        return pending != 0;
    }

    void suspend() throws IOException, JSONException {
        request(3, act("suspend"));
    }

    boolean reconnect(String bind, String hint) throws IOException, JSONException {
        return request(3, act("reconnect").put("bind", bind).put("hint", hint))
                .getBoolean("write");
    }

    @Override public void close() {
        checkThread();
        if (handle != 0) release(handle);
        handle = route = pending = 0;
        closed = true;
    }
}
