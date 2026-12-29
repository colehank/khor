package dev.khor.rebuild.terminal;

import android.app.AlertDialog;
import android.os.SystemClock;
import android.view.WindowManager;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.Executor;
import org.json.JSONArray;
import org.json.JSONObject;
import static dev.khor.rebuild.terminal.MobileTask.require;

/** One authenticated view. The UI never owns a client, stream, cursor proof or input ID. */
final class ShellScreen {
    private final WorkbenchActivity screen;
    private final Runnable back;
    private final TerminalView terminal;
    private final MobileTask store;
    private final MobileTask.State task;
    private final Executor worker = WorkbenchActivity.WORKER;
    private final InputFlow writes = new InputFlow();
    private final TerminalView.InputSink inputSink = new TerminalView.InputSink() {
        @Override public boolean enqueue(TerminalView.Binding binding, byte[] bytes) {
            return ShellScreen.this.enqueue(binding, bytes);
        }
        @Override public void boundary(TerminalView.Binding binding) {
            if (binding == owner && ready && showing) writes.boundary();
        }
    };
    private volatile long generation;
    // Main thread only.
    private TerminalView.Binding owner;
    private boolean showing, ready, closed, polling, retired, held;
    private long cursor, fileCheck;
    private AlertDialog preview;
    // Worker only.
    private MobileClient client;
    private long handle;
    private boolean suspended;
    private int issue;

    ShellScreen(WorkbenchActivity screen, MobileTask store, MobileTask.State task, Runnable back) {
        this.screen = screen;
        this.back = back;
        this.store = store;
        this.task = task;
        terminal = new TerminalView(screen);
    }

    private void fileAction() {
        JSONObject file = store.selected.optJSONObject("file");
        if (file != null) screen.action("预览 " + file.optString("resource"), () -> {
            if (ready && preview == null) file(generation, false);
        });
    }

    void start() { resume(); }

    void resume() {
        if (closed || showing) return;
        if (retired) {
            screen.page("终端", back);
            screen.status("请返回任务重新核实授权");
            return;
        }
        if (held) pause();
        showing = true;
        screen.layout(task.locator.optString("label"), back, terminal);
        terminal.lifecycle(true);
        screen.status("正在核实终端权限");
        long ticket = ++generation, epoch = MobileClient.epoch();
        worker.execute(() -> {
            if (ticket != generation) return;
            try {
                boolean control = store.selected.getBoolean("write");
                if (issue != 0) throw new MobileClient.Failure(issue);
                if (client == null) {
                    JSONObject selection = new JSONObject(store.selected.toString()).put("task", task.binding);
                    client = new MobileClient(screen.getFilesDir());
                    try {
                        handle = client.open(selection, epoch, store.publicRelay, store.publicRelayMode);
                    } catch (Exception error) {
                        client.close();
                        client = null;
                        throw error;
                    }
                } else {
                    require(suspended);
                    boolean access = client.reconnect(store.selected.getString("bind"), store.selected.getString("hint"));
                    suspended = false;
                    require(access == control);
                    reconcile(ticket);
                }
                long authority = handle;
                screen.main.post(() -> {
                    if (ticket != generation) return;
                    owner = owner == null ? terminal.attach(authority, control, inputSink)
                            : terminal.resume(owner, control);
                    if (owner == null) { failed(ticket, MobileClient.STALE); return; }
                    ready = true;
                    fileAction();
                    screen.status(control ? "" : "只读");
                    poll();
                });
            } catch (Exception failure) { report(ticket, failure); }
        });
    }

    private boolean enqueue(TerminalView.Binding binding, byte[] data) {
        if (binding != owner || !ready || !showing) return false;
        if (!writes.offer(binding, generation, data)) {
            long ticket = generation;
            screen.main.post(() -> failed(ticket, MobileClient.BUSY));
            return false;
        }
        poll();
        return true;
    }

    private void reconcile(long ticket) throws Exception {
        for (int attempt = 0; client.awaiting() && attempt < 12; attempt++) {
            if (ticket != generation) return;
            if (attempt > 0) Thread.sleep(125);
            if (client.receipt()) return;
        }
        if (client.awaiting()) throw new MobileClient.Failure(MobileClient.PENDING);
    }

    private static byte[] decode(JSONObject block) throws Exception {
        JSONArray values = block.getJSONArray("bytes");
        byte[] bytes = new byte[values.length()];
        for (int i = 0; i < bytes.length; i++) bytes[i] = (byte)values.getInt(i);
        return bytes;
    }

    private void poll() {
        if (!showing || !ready || polling) return;
        polling = true;
        long ticket = generation, from = cursor;
        TerminalView.Binding binding = owner;
        worker.execute(() -> {
            if (ticket != generation) return;
            try {
                writes.writeTurn(binding, ticket, () -> ticket == generation, next -> {
                    if (!client.input(next)) reconcile(ticket);
                });
                if (ticket != generation) return;
                JSONObject output = client.read(from);
                byte[] bytes = decode(output);
                long nextCursor = output.getLong("next");
                boolean gap = output.getBoolean("gap"), exited = output.getBoolean("exited");
                screen.main.post(() -> {
                    if (ticket != generation || binding != owner) return;
                    polling = false;
                    if (gap || (bytes.length > 0 && !terminal.receive(binding, bytes))) {
                        failed(ticket, MobileClient.STALE);
                        return;
                    }
                    cursor = nextCursor;
                    if (exited) { failed(ticket, MobileClient.STALE); return; }
                    if (preview != null && SystemClock.elapsedRealtime() >= fileCheck) file(ticket, true);
                    screen.main.postDelayed(() -> {
                        if (ticket == generation) poll();
                    }, !writes.isEmpty() ? 0 : bytes.length == 0 ? 500 : 60);
                });
            } catch (Exception failure) { report(ticket, failure); }
        });
    }

    private boolean reading;
    private void file(long ticket, boolean refresh) {
        if (reading || ticket != generation || !ready) return;
        reading = true;
        fileCheck = SystemClock.elapsedRealtime() + 3000;
        AlertDialog prior = preview;
        worker.execute(() -> {
            if (ticket != generation) return;
            try {
                JSONObject result = client.file(0);
                byte[] bytes = decode(result);
                boolean partial = result.getLong("length") > bytes.length;
                screen.main.post(() -> {
                    if (ticket != generation) return;
                    reading = false;
                    if (refresh || prior != preview) return;
                    preview = new AlertDialog.Builder(screen).setTitle(partial ? "文件预览 · 节选" : "文件预览")
                            .setMessage(new String(bytes, StandardCharsets.UTF_8)).setPositiveButton("完成", null).create();
                    preview.getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
                    preview.setOnDismissListener(d -> { if (preview == d) preview = null; });
                    preview.show();
                });
            } catch (Exception error) {
                int code = code(error);
                if (code == MobileClient.REVOKED || code == MobileClient.STALE_TASK) {
                    report(ticket, error);
                    return;
                }
                screen.main.post(() -> {
                    if (ticket != generation) return;
                    reading = false;
                    clearFile();
                    screen.status(code == MobileClient.FILE_DENIED
                            ? "文件授权或版本已变化，终端仍可用" : "暂时无法核实文件");
                });
            }
        });
    }

    private void clearFile() {
        if (preview != null) preview.dismiss();
        preview = null;
    }

    private static int code(Exception error) {
        return error instanceof MobileClient.Failure ? ((MobileClient.Failure)error).code : 0;
    }

    private void report(long ticket, Exception error) {
        int code = code(error);
        screen.main.post(() -> failed(ticket, code));
    }

    private void failed(long ticket, int code) {
        if (ticket != generation) return;
        retired = code == MobileClient.REVOKED || code == MobileClient.STALE_TASK
                || code == MobileClient.STALE || code == MobileClient.REFUSED;
        if (!retired && ready && terminal.hold(owner)) {
            held = true;
            stopTransport();
            screen.layout(task.locator.optString("label"), back, terminal);
        } else {
            pause();
            screen.page("终端", back);
        }
        if (retired) {
            terminal.revoke(owner);
            owner = null;
            release();
            screen.status(code == MobileClient.REVOKED ? "终端授权已失效" : "请返回任务重新核实终端与版本");
        } else {
            screen.status(code == MobileClient.PENDING ? "输入结果待核实，不会重发"
                    : code == MobileClient.BUSY ? "输入积压，已停止接收" : "连接暂时不可用，未确认的输入不会重发");
            screen.action("重新核实连接", this::resume);
        }
    }

    void pause() {
        if (!showing && !held) return;
        if (showing) stopTransport();
        held = false;
        TerminalView.Binding paused = terminal.lifecycle(false);
        if (paused != null) owner = paused;
    }

    private void stopTransport() {
        generation++;
        showing = ready = reading = polling = false;
        clearFile();
        writes.clear();
        worker.execute(() -> {
            if (client == null || suspended || issue != 0) return;
            try {
                client.suspend();
                suspended = true;
            } catch (Exception error) {
                // A failed Suspend has no usable proof to resume. Never
                // automatically claim a fresh writer or replay prior input.
                issue = code(error) == MobileClient.REVOKED ? MobileClient.REVOKED : MobileClient.STALE;
            }
        });
    }

    private void release() {
        worker.execute(() -> {
            if (client != null) client.close();
            client = null;
        });
    }

    void close() {
        if (closed) return;
        closed = true;
        pause();
        terminal.close();
        release();
    }
}
