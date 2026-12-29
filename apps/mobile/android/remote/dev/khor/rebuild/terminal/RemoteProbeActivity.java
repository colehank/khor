package dev.khor.rebuild.terminal;

import android.app.Activity;
import android.os.Bundle;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Test-only. The runner supplies a public ID and port in this APK's sandbox.
 * No exported Intent accepts transport configuration, access or commands. */
public final class RemoteProbeActivity extends Activity {
    private static final String HOST = "10.0.2.2";
    private TerminalView terminal;
    private TerminalView.Binding owner;
    private volatile boolean stopped;
    private boolean started;
    private String stage = "setup", actor, node, bind, hint;

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        terminal = new TerminalView(this);
        setContentView(terminal);
    }

    @Override public void onResume() {
        super.onResume();
        if (started) return;
        started = true;
        terminal.lifecycle(true);
        // This thread owns every blocking ABI call, including close.
        new Thread(null, this::runProbe, "KhorTransport", 4 * 1024 * 1024).start();
    }

    @Override public void onPause() {
        stopped = true;
        MobileClient.invalidate();
        terminal.lifecycle(false);
        super.onPause();
    }

    @Override public void onDestroy() {
        terminal.close();
        super.onDestroy();
    }

    private void ui(Runnable task) throws Exception {
        FutureTask<Void> callback = new FutureTask<>(() -> {
            require(!stopped);
            task.run();
        }, null);
        runOnUiThread(callback);
        callback.get(5, TimeUnit.SECONDS);
    }

    private static void require(boolean ok) {
        if (!ok) throw new IllegalStateException("check failed");
    }

    private void save(String name, String value) throws IOException {
        try (FileOutputStream out = openFileOutput(name, MODE_PRIVATE)) {
            out.write(value.getBytes(StandardCharsets.UTF_8));
        }
    }

    private void phase(String name) throws IOException {
        stage = name;
        save("phase", name);
    }

    private String waitFor(String name) throws Exception {
        File file = new File(getFilesDir(), name);
        for (int tick = 0; tick < 400 && !file.isFile(); tick++) {
            require(!stopped);
            Thread.sleep(50);
        }
        require(!stopped && file.length() > 0 && file.length() <= 256);
        byte[] data = new byte[(int)file.length()];
        try (FileInputStream input = openFileInput(name)) {
            require(input.read(data) == data.length && input.read() == -1);
        }
        require(file.delete());
        return new String(data, StandardCharsets.UTF_8);
    }

    private static JSONObject action(String name) throws JSONException {
        return new JSONObject().put("op", name);
    }

    private JSONObject peer() throws JSONException {
        return new JSONObject().put("actor", actor).put("node", node);
    }

    private JSONObject route() throws JSONException {
        return peer().put("bind", bind).put("hint", hint);
    }

    private void runProbe() {
        try {
            String mode = waitFor("mode");
            require(mode.equals("task") || mode.equals("review"));
            try (MobileClient client = new MobileClient(getFilesDir())) {
                pair(client);
                if (mode.equals("review")) {
                    review(client);
                } else {
                    task(client);
                }
            }
            MobileClient.invalidate();
            phase("passed");
        } catch (Exception failure) {
            String detail = failure instanceof MobileClient.Failure
                    ? Integer.toString(((MobileClient.Failure)failure).code)
                    : failure instanceof JSONException ? "-json" : "-check";
            try {
                phase("failed-" + stage + detail);
            } catch (IOException ignored) {}
        }
    }

    private void pair(MobileClient client) throws Exception {
        phase("startup");
        require(client.directory(action("identity")).isNull("actor"));
        actor = client.directory(action("initialize")).getString("actor");
        save("actor", actor);
        phase("identity");
        JSONObject peer = new JSONObject(waitFor("peer"));
        node = peer.getString("node");
        int port = peer.getInt("port");
        require(!actor.equals(node) && node.matches("[a-f0-9]{64}") && port > 0 && port <= 65535);
        hint = HOST + ":" + port;
        phase("interface");
        try (DatagramSocket socket = new DatagramSocket()) {
            socket.connect(InetAddress.getByName(HOST), port);
            String address = socket.getLocalAddress().getHostAddress();
            require(address.startsWith("10.0.2."));
            bind = address + ":0";
        }
        phase("candidate");
        long proposal = client.directory(route().put("op", "preview")).getLong("proposal");
        require(client.directory(action("peers").put("actor", actor).put("offset", 0))
                .getJSONArray("ids").length() == 0);
        phase("confirm");
        require(client.directory(peer().put("op", "confirm").put("proposal", proposal)).getBoolean("paired"));
        MobileClient.invalidate();
    }

    private JSONArray catalog(MobileClient client) throws Exception {
        JSONObject result = client.directory(route().put("op", "catalog"));
        require(result.getBoolean("sourcesConfirmed") && result.isNull("next"));
        return result.getJSONArray("entries");
    }

    private JSONObject select(MobileClient client) throws Exception {
        phase("catalog");
        require(catalog(client).length() == 0);
        phase("empty");
        waitFor("granted");
        JSONArray entries = catalog(client);
        JSONObject shell = null, file = null;
        for (int index = 0; index < entries.length(); index++) {
            JSONObject entry = entries.getJSONObject(index);
            if ("session".equals(entry.getString("kind")) && "input".equals(entry.getString("capability")))
                shell = entry;
            if ("file".equals(entry.getString("kind")) && "read".equals(entry.getString("capability")))
                file = entry;
        }
        require(entries.length() == 3 && shell != null && file != null && shell.getBoolean("inputReady"));
        require("available".equals(shell.getString("availability")) && "document".equals(file.getString("resource")));
        return route().put("session", shell.getString("resource")).put("generation", shell.getString("generation"))
                .put("attachment", "android-task").put("write", true)
                .put("file", new JSONObject().put("resource", "document").put("generation", file.getString("generation")));
    }

    private static byte[] bytes(JSONObject response) throws JSONException {
        JSONArray values = response.getJSONArray("bytes");
        byte[] data = new byte[values.length()];
        for (int i = 0; i < data.length; i++) data[i] = (byte)values.getInt(i);
        return data;
    }

    private void output(MobileClient client) throws Exception {
        long cursor = 0;
        StringBuilder transcript = new StringBuilder();
        for (int attempt = 0; attempt < 24; attempt++) {
            JSONObject output = client.read(cursor);
            require(!output.getBoolean("exited") && !output.getBoolean("gap"));
            cursor = output.getLong("next");
            byte[] data = bytes(output);
            if (data.length > 0) {
                ui(() -> require(terminal.receive(owner, data)));
                transcript.append(new String(data, StandardCharsets.UTF_8));
                if (transcript.indexOf("KHOR-PTY") >= 0) return;
            }
            Thread.sleep(100);
        }
        throw new IllegalStateException("output absent");
    }

    private void input(MobileClient client, long handle) throws Exception {
        phase("input");
        ArrayBlockingQueue<byte[]> tx = new ArrayBlockingQueue<>(1);
        ui(() -> {
            owner = terminal.attach(handle, true, (ticket, data) -> ticket == owner && tx.offer(data));
            require(owner != null && terminal.onCreateInputConnection(new EditorInfo())
                    .commitText("printf X >> android-result; printf 'KH%s\\n' OR-PTY\n", 1));
        });
        require(!stopped && tx.size() == 1);
        boolean confirmed = client.input(tx.remove());
        // Never resubmit input. Only poll the original receipt, with a bound.
        for (int tick = 0; tick < 24 && !confirmed; tick++) {
            Thread.sleep(100);
            confirmed = client.receipt();
        }
        require(confirmed);
        phase("output");
        output(client);
        phase("preview");
        require(Arrays.equals(bytes(client.file(0)), "Android task preview\n".getBytes(StandardCharsets.UTF_8)));
    }

    private interface Operation { void run() throws Exception; }
    private void expect(int code, Operation operation) throws Exception {
        try {
            operation.run();
        } catch (MobileClient.Failure failure) {
            if (failure.code == code) return;
            throw failure;
        }
        throw new IllegalStateException("unexpected access");
    }

    private void task(MobileClient client) throws Exception {
        JSONObject selected = select(client);
        long epoch = MobileClient.epoch();
        phase("info");
        String store = client.task(selected, epoch, action("info")).getString("store");
        JSONObject lookup = action("lookup").put("store", store).put("request", "android-once");
        phase("submit");
        JSONObject created = client.task(selected, epoch, action("submit").put("store", store)
                .put("request", "android-once").put("goal", "Test Android Task"));
        JSONObject ref = created.getJSONObject("task");
        require(node.equals(ref.getString("node")) && created.getLong("revision") == 1);
        phase("binding");
        JSONObject binding = client.task(selected, epoch, action("bind").put("task", ref)
                .put("revision", 1)).getJSONObject("binding");
        require(selected.getString("session").equals(binding.getString("session"))
                && selected.getString("generation").equals(binding.getString("generation")));
        phase("open");
        JSONObject bound = new JSONObject(selected.toString()).put("task", binding);
        input(client, client.open(bound, epoch));
        phase("suspend");
        ui(() -> terminal.lifecycle(false));
        MobileClient.invalidate();
        client.suspend();
        phase("suspended");
        waitFor("restarted");
        phase("old-writer");
        expect(MobileClient.OFFLINE, () -> client.reconnect(bind, hint));
        client.close();

        // An explicit reopen must look up the original revision and locator.
        phase("lookup");
        try (MobileClient again = new MobileClient(getFilesDir())) {
            long fresh = MobileClient.epoch();
            require(fresh != epoch);
            expect(MobileClient.STALE, () -> again.task(selected, epoch, lookup));
            JSONObject status = again.task(selected, fresh, lookup);
            require(status.getLong("revision") == 1 && status.getJSONObject("task")
                    .getString("task").equals(ref.getString("task")));
            phase("reopen");
            long handle = again.open(bound.put("task", status.getJSONObject("binding")), fresh);
            require(handle != 0);
            ui(() -> {
                terminal.lifecycle(true);
                owner = terminal.attach(handle, true, (ticket, data) -> false);
                require(owner != null);
            });
            phase("expired-file");
            expect(MobileClient.FILE_DENIED, () -> again.file(0));
            output(again);
            phase("resumed");
            waitFor("revoked");
            phase("revocation");
            expect(MobileClient.REVOKED, () -> again.input(new byte[]{'X'}));
            ui(() -> {
                terminal.revoke(owner);
                require(!terminal.onCheckIsTextEditor() && !terminal.receive(owner, new byte[]{'X'}));
            });
        }
    }

    private JSONObject reviewQuery(MobileClient client, JSONObject query) throws Exception {
        return client.directory(route().put("op", "review").put("query", query));
    }

    private JSONObject ticket(MobileClient client, JSONObject query) throws Exception {
        JSONObject result = reviewQuery(client, query);
        require("confirmed".equals(result.getString("state")));
        return result.getJSONObject("entry");
    }

    private static JSONObject identify(String action, JSONObject item) throws JSONException {
        return action(action).put("manifest", item.getString("manifest")).put("request", item.getString("request"));
    }

    private void decide(MobileClient client, JSONObject item, boolean approve) throws Exception {
        String outcome = approve ? "approved" : "declined";
        require("pending".equals(item.getJSONObject("outcome").getString("state")));
        // One answer only, followed by a read on the same manifest and request.
        ticket(client, identify("answer", item).put("approve", approve));
        JSONObject read = ticket(client, identify("status", item));
        require(read.getString("request").equals(item.getString("request"))
                && outcome.equals(read.getJSONObject("outcome").getString("state")));
        phase(outcome);
    }

    private void denied(MobileClient client, JSONObject entry) throws Exception {
        JSONObject result = reviewQuery(client, identify("status", entry));
        require("denied".equals(result.getString("state")) && !result.has("entry"));
    }

    private void review(MobileClient client) throws Exception {
        phase("inbox");
        JSONObject result = reviewQuery(client, action("inbox"));
        require("confirmed".equals(result.getString("state")) && result.isNull("entry"));
        phase("empty");
        waitFor("requested");
        JSONObject original = ticket(client, action("inbox"));
        require(node.equals(original.getJSONObject("artifact").getJSONObject("task").getString("node")));
        phase("pending");
        waitFor("checked");
        decide(client, original, false);
        waitFor("reissued");
        phase("regrant");
        denied(client, original);
        JSONObject fresh = ticket(client, action("inbox"));
        require(!original.getString("request").equals(fresh.getString("request"))
                && original.getString("manifest").equals(fresh.getString("manifest")));
        decide(client, fresh, true);
        waitFor("revoked");
        phase("revocation");
        denied(client, fresh);
    }
}
