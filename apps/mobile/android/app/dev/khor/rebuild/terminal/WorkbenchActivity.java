package dev.khor.rebuild.terminal;

import android.content.SharedPreferences;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.LinkProperties;
import android.net.NetworkCapabilities;
import android.os.Bundle;
import android.os.Handler;
import java.util.ArrayList;
import java.lang.ref.WeakReference;
import java.util.concurrent.Executor;
import java.util.concurrent.Executors;
import java.util.function.Consumer;
import org.json.JSONArray;
import org.json.JSONObject;
import static dev.khor.rebuild.terminal.MobileTask.fields;
import static dev.khor.rebuild.terminal.MobileTask.require;

/** Explicit selection only. Intents cannot provide a peer, credentials or an operation. */
public final class WorkbenchActivity extends MobileScreen {
    static final Executor WORKER = Executors.newSingleThreadExecutor(
            job -> new Thread(null, job, "KhorMobile", 4 * 1024 * 1024));
    final Handler main = new Handler(android.os.Looper.getMainLooper());
    private volatile long pageID;
    private volatile boolean active;
    private ConnectivityManager connectivity;
    private Network current;
    private final NetworkChangeGate networkChanges = new NetworkChangeGate();
    private Runnable returnTo = this::devices;
    private String actor;
    private Endpoint endpoint;
    private MobileTask tasks;
    private MobileTask shownStore;
    private MobileTask.State shownTask;
    private ShellScreen shell;
    private ReviewScreen inbox;

    boolean reviewing(ReviewScreen review) { return active && inbox == review; }
    SharedPreferences journal;

    private void networkEvent(long ticket, Runnable action) {
        main.post(() -> { if (networkChanges.accepts(ticket)) action.run(); });
    }

    private ConnectivityManager.NetworkCallback watcher;

    private static final class PathWatcher extends ConnectivityManager.NetworkCallback {
        private final WeakReference<WorkbenchActivity> screen;
        private final long ticket;
        PathWatcher(WorkbenchActivity screen, long ticket) {
            this.screen = new WeakReference<>(screen);
            this.ticket = ticket;
        }
        private WorkbenchActivity current() {
            WorkbenchActivity owner = screen.get();
            return owner != null && owner.networkChanges.accepts(ticket) ? owner : null;
        }
        @Override public void onAvailable(Network path) {
            WorkbenchActivity owner = current();
            if (owner != null && owner.networkChanges.available(ticket, path)) owner.networkEvent(ticket, () -> {
                if (owner.networkChanges.isPath(ticket, path)) owner.pathChanged(path);
            });
        }
        @Override public void onLost(Network path) {
            WorkbenchActivity owner = current();
            if (owner != null && owner.networkChanges.lost(ticket, path)) owner.networkEvent(ticket, () -> {
                if (owner.networkChanges.isPath(ticket, null)) owner.pathChanged(null);
            });
        }
        @Override public void onLinkPropertiesChanged(Network path, LinkProperties properties) {
            WorkbenchActivity owner = current();
            // Keep the system callback snapshot read-only; no hidden copy API.
            if (owner != null && owner.networkChanges.links(ticket, path, properties)) owner.networkEvent(ticket, () -> {
                if (owner.networkChanges.isPath(ticket, path)) MobileClient.networkChanged();
            });
        }
        @Override public void onCapabilitiesChanged(Network path, NetworkCapabilities capabilities) {
            WorkbenchActivity owner = current();
            if (owner == null) return;
            int transports = 0;
            // Only transport types, never signal strength or bandwidth.
            for (int type = 0; type <= NetworkCapabilities.TRANSPORT_VPN; type++)
                if (capabilities.hasTransport(type)) transports |= 1 << type;
            if (owner.networkChanges.transports(ticket, path, transports)) owner.networkEvent(ticket, () -> {
                if (owner.networkChanges.isPath(ticket, path)) MobileClient.networkChanged();
            });
        }
    }

    private boolean watchNetwork(long ticket) {
        // One registration owns one immutable foreground window. Even if the
        // system delivers an old callback after resume, it keeps its old ticket.
        PathWatcher candidate = new PathWatcher(this, ticket);
        if (!networkChanges.register(ticket,
                () -> connectivity.registerDefaultNetworkCallback(candidate),
                () -> connectivity.unregisterNetworkCallback(candidate))) return false;
        watcher = candidate; // Own it only after successful registration.
        return true;
    }

    private void stopNetwork() {
        if (watcher == null) return;
        ConnectivityManager.NetworkCallback old = watcher;
        watcher = null;
        try { connectivity.unregisterNetworkCallback(old); }
        catch (RuntimeException unavailable) {
            // The fixed-ticket weak callback stays retired even if the system
            // cannot complete unregister; continue the binding teardown.
            if (active) status("网络变化监听不可用，请重新核实连接");
        }
    }

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        journal = getSharedPreferences("private-locators", MODE_PRIVATE);
        connectivity = getSystemService(ConnectivityManager.class);
        current = connectivity.getActiveNetwork();
        page("任务", null);
    }

    @Override public void onResume() {
        super.onResume();
        active = true;
        current = connectivity.getActiveNetwork();
        networkChanges.enter(current);
        long ticket = networkChanges.ticket(), revision = networkChanges.revision(ticket);
        boolean watching = watchNetwork(ticket);
        Network actual = connectivity.getActiveNetwork();
        current = watching ? (Network)networkChanges.reconcile(ticket, revision, actual) : actual;
        MobileClient.networkChanged();
        if (shell != null) shell.resume();
        else returnTo.run();
        if (!watching) status("网络变化监听不可用，返回前台后可重新核实");
    }

    @Override public void onPause() {
        active = false;
        networkChanges.leave();
        stopNetwork();
        retirePage();
        if (shell != null) shell.pause();
        page("任务", null);
        super.onPause();
    }

    @Override public void onDestroy() {
        networkChanges.leave();
        stopNetwork();
        main.removeCallbacksAndMessages(null);
        releaseShell();
        super.onDestroy();
    }

    private void pathChanged(Network next) {
        if (java.util.Objects.equals(current, next)) return;
        current = next;
        MobileClient.networkChanged();
        retirePage();
        if (!active) return;
        if (shell != null) {
            shell.pause();
            if (next != null) shell.resume();
            else status("网络暂时不可用，恢复后会重新核实");
        } else if (next != null) {
            returnTo.run();
        } else {
            status("网络暂时不可用，恢复后会重新核实");
        }
    }

    private void retirePage() {
        pageID++;
        busy = false;
        dismissPrompt();
        MobileClient.invalidate();
    }

    private void releaseShell() {
        if (shell != null) shell.close();
        shell = null;
    }

    interface Work<T> { T run(MobileClient client, long epoch) throws Exception; }

    <T> void perform(String message, Work<T> request, Consumer<T> show) {
        perform(message, request, show, failure -> {
            if (failure == MobileClient.REVOKED || failure == MobileClient.STALE_TASK
                    || failure == MobileClient.REFUSED) {
                status("授权或任务版本已变化，请重新核实");
            } else {
                status("暂时无法核实，已保留当前页面");
            }
        });
    }

    <T> void perform(String message, Work<T> request, Consumer<T> show, Consumer<Integer> fail) {
        if (busy || !active) return;
        busy = true;
        long ticket = ++pageID, epoch = MobileClient.epoch();
        status(message);
        WORKER.execute(() -> {
            if (!live(ticket)) return;
            try (MobileClient client = new MobileClient(getFilesDir())) {
                T result = request.run(client, epoch);
                main.post(() -> {
                    if (!live(ticket)) return;
                    busy = false;
                    status("");
                    show.accept(result);
                });
            } catch (Exception error) {
                int code = error instanceof MobileClient.Failure ? ((MobileClient.Failure)error).code : 0;
                main.post(() -> {
                    if (!live(ticket)) return;
                    busy = false;
                    fail.accept(code);
                });
            }
        });
    }

    private boolean live(long ticket) { return active && pageID == ticket; }

    void restore(Runnable next) { returnTo = next; }

    private void devices() {
        retirePage();
        releaseShell();
        inbox = null;
        endpoint = null;
        tasks = null;
        returnTo = this::devices;
        page("执行设备", null);
        action("刷新", this::devices);
        perform("正在读取本机身份", (client, ignored) -> {
            String id = client.directory(fields("op", "identity")).optString("actor", "");
            ArrayList<String> nodes = new ArrayList<>();
            if (id.isEmpty() || "null".equals(id)) return new String[0];
            nodes.add(id);
            for (int offset = 0; ; ) {
                JSONObject result = client.directory(fields("op", "peers", "actor", id, "offset", offset));
                JSONArray ids = result.getJSONArray("ids");
                for (int i = 0; i < ids.length(); i++) nodes.add(ids.getString(i));
                if (!result.getBoolean("more")) break;
                require(ids.length() > 0 && nodes.size() < 4096);
                offset += ids.length();
            }
            return nodes.toArray(new String[0]);
        }, this::showDevices);
    }

    private void showDevices(String[] nodes) {
        page("执行设备", null);
        if (nodes.length == 0) {
            actor = null;
            note("当前设备", "先在本机创建设备身份，再与执行设备配对。");
            action("创建设备身份", () -> perform("正在创建设备身份",
                    (client, epoch) -> client.directory(fields("op", "initialize")), result -> devices()));
        } else {
            actor = nodes[0];
            note("本机公开 ID · 在执行设备上配对", actor);
            for (int i = 1; i < nodes.length; i++) {
                String node = nodes[i];
                action(node, () -> connection(node));
            }
            action("添加执行设备", () -> connect(null));
        }
        action("刷新", this::devices);
    }

    private enum RouteMode { DIRECT, RELAY, AUTOMATIC, CONFIGURED }

    private void connect(String known) {
        if (new java.io.File(getFilesDir(), "device/network.json").exists()) {
            routeFields(known, RouteMode.CONFIGURED);
            return;
        }
        page("选择连接方式", () -> {
            if (known == null) devices();
            else connection(known);
        });
        action("直连", () -> routeFields(known, RouteMode.DIRECT));
        action("自动直连与中继", () -> routeFields(known, RouteMode.AUTOMATIC));
        action("公共中继", () -> routeFields(known, RouteMode.RELAY));
    }

    private void routeFields(String known, RouteMode mode) {
        boolean relay = mode == RouteMode.RELAY || mode == RouteMode.AUTOMATIC;
        boolean provisioned = mode == RouteMode.CONFIGURED;
        String[] labels;
        if (relay) labels = known == null ? new String[]{"执行设备 ID", "HTTPS 中继地址"}
                : new String[]{"HTTPS 中继地址"};
        else labels = known == null ? new String[]{"执行设备 ID", "本机地址", "对端地址"}
                : new String[]{"本机地址", "对端地址"};
        String[] initial = new String[labels.length];
        if (known != null && endpoint != null && known.equals(endpoint.node)) {
            if (relay) initial[0] = endpoint.publicRelay;
            else if (endpoint.publicRelay == null) {
                initial[0] = endpoint.bind;
                initial[1] = endpoint.hint;
            }
        }
        String detail = mode == RouteMode.AUTOMATIC
                ? "自动尝试直连，必要时使用指定的 HTTPS 中继。中继能看到连接地址和流量大小。请勿输入密钥。"
                : relay ? "仅使用指定的 HTTPS 中继。中继能看到连接地址和流量大小。请勿输入密钥。"
                : provisioned ? "沿用已配置的网络策略。仅中继时两个地址均填 relay，直连时填写本机 IP:0 和对端 IP:端口。"
                : "填写本机 IP:0 和对端 IP:端口。";
        prompt(known == null ? "配对执行设备" : "访问执行设备", detail, labels, initial, values -> {
            String id = known == null ? values[0] : known;
            if (!id.matches("[0-9a-f]{64}") || actor.equals(id)) {
                status("请核对执行设备 ID");
                return;
            }
            Endpoint target;
            if (relay) {
                target = Endpoint.publicRoute(actor, id, values[values.length - 1], mode == RouteMode.AUTOMATIC);
                if (target == null) { status("请核对 HTTPS 中继地址"); return; }
            } else {
                String local = values[values.length - 2], hint = values[values.length - 1];
                if (local.isEmpty() || hint.isEmpty() || !provisioned && ("relay".equals(local) || "relay".equals(hint) || "native-auto".equals(local) || "native-auto".equals(hint))) {
                    status("请核对连接地址");
                    return;
                }
                target = new Endpoint(actor, id, local, hint);
            }
            retirePage();
            if (known == null) preview(target);
            else { endpoint = target; connection(known); }
        });
    }

    private void preview(Endpoint target) {
        perform("正在核对设备身份", (client, epoch) -> client.directory(target.query("preview"), target.publicRelay, target.publicRelayMode), reply -> {
            long token = reply.optLong("proposal");
            long remaining = Math.min(60, reply.optLong("seconds"));
            if (token <= 0 || remaining <= 0) { status("本次验证已失效"); return; }
            Runnable cancel = () -> perform("正在取消配对", (client, epoch) ->
                    client.directory(target.pair("cancel", token)), result -> devices(), code -> devices());
            page("核对执行设备", cancel);
            note("执行设备 ID", target.node);
            target.showAddress(this);
            note("请在 " + remaining + " 秒内确认", "配对后仍需对端单独授予资源权限。");
            action("确认配对", () -> perform("正在配对", (client, epoch) ->
                    client.directory(target.pair("confirm", token)), result -> {
                        endpoint = target;
                        connection(target.node);
                    }, code -> devices()));
            action("取消", cancel);
            long ticket = pageID;
            main.postDelayed(() -> { if (live(ticket)) cancel.run(); }, remaining * 1000);
        }, code -> {
            if (code == MobileClient.REFUSED || code == MobileClient.REVOKED)
                status("无法验证设备，请核对设备 ID、地址和配对状态");
            else if (code == MobileClient.STALE || code == MobileClient.STALE_TASK)
                status("连接已变化，请重新核对设备");
            else if (code == MobileClient.BUSY)
                status("连接繁忙，请稍后重新验证");
            else status("暂时联系不到执行设备，请核对网络和地址");
        });
    }

    private void connection(String node) {
        releaseShell();
        tasks = null;
        inbox = null;
        returnTo = () -> connection(node);
        page("执行设备", this::devices);
        note("设备 ID", node);
        if (endpoint == null || !node.equals(endpoint.node)) {
            action("填写连接地址", () -> connect(node));
        } else {
            Endpoint target = endpoint;
            target.showAddress(this);
            action("终端和文件", () -> catalog(target));
            action("原任务进度", () -> deliveries(target));
            action("查看审批", () -> {
                inbox = new ReviewScreen(this, target, () -> connection(node));
                inbox.first();
            });
            action("修改地址", () -> connect(node));
        }
        action("移除配对", () -> confirm("从本机移除配对？", node, "移除", () ->
                perform("正在移除配对", (client, epoch) -> client.directory(
                        fields("op", "remove", "node", node, "actor", actor)), result -> devices())));
    }

    private void catalog(Endpoint target) {
        returnTo = () -> catalog(target);
        page("终端和文件", () -> connection(target.node));
        action("刷新授权", returnTo);
        perform("正在读取授权", (client, epoch) -> target.catalog(client), list ->
                list.show(this, () -> connection(target.node), selection -> {
                    MobileClient.invalidate();
                    tasks = new MobileTask(journal, selection, target.publicRelay, target.publicRelayMode);
                    taskList();
                }));
    }

    private void deliveries(Endpoint target) {
        returnTo = () -> deliveries(target);
        page("原任务进度", () -> connection(target.node));
        note("只查询本机原请求", "不恢复终端权限，不重发执行。");
        perform("正在读取本机记录", (client, epoch) -> MobileTask.deliveries(journal, target.actor, target.node), rows -> {
            if (rows.isEmpty()) note("此设备没有原任务记录", "");
            for (JSONObject row : rows) action(row.optString("label"), () -> {
                JSONObject selection = fields("actor", target.actor, "node", target.node,
                        "session", row.optString("session"), "generation", row.optString("generation"),
                        "attachment", java.util.UUID.randomUUID().toString(), "write", false,
                        "bind", target.bind, "hint", target.hint);
                MobileClient.invalidate();
                tasks = new MobileTask(journal, selection, target.publicRelay, target.publicRelayMode);
                inspect(row);
            });
        });
    }

    private void taskList() {
        releaseShell();
        returnTo = this::taskList;
        MobileTask store = tasks;
        page("任务", () -> catalog(endpoint));
        note(store.selected.optBoolean("write") ? "控制终端" : "只读终端", store.selected.optString("session"));
        action("新建任务", () -> prompt("新建任务", "创建后可将当前终端绑定到任务。", new String[]{"目标"},
                new String[]{""}, fields -> {
                    if (fields[0].isEmpty() || fields[0].getBytes(java.nio.charset.StandardCharsets.UTF_8).length > 512) {
                        status("请输入不超过 512 字节的目标");
                        return;
                    }
                    perform("正在创建任务", (client, epoch) -> store.create(client, epoch, fields[0]),
                            this::showTask, code -> {
                        taskList();
                        status("创建结果待核实，请打开刚才的任务查询");
                    });
                }));
        action("按 ID 打开", () -> prompt("打开任务", "仅查询已选设备上的任务。",
                new String[]{"任务库 ID", "任务 ID"}, new String[]{"", ""}, input ->
                        perform("正在查询任务", (client, epoch) -> store.find(client, epoch, input[0], input[1]), this::showTask)));
        perform("正在读取本机记录", (client, epoch) -> store.entries(), entries -> {
            for (JSONObject row : entries) action(row.optString("label") + (row.isNull("ref") ? " · 待核实" : ""),
                    () -> inspect(row));
        });
    }

    private void inspect(JSONObject row) {
        MobileTask store = tasks;
        returnTo = () -> inspect(row);
        if (shownStore != store || shownTask == null
                || !shownTask.locator.optString("request").equals(row.optString("request"))) {
            page("任务", this::taskList);
            action("刷新任务", returnTo);
        }
        perform("正在核实任务", (client, epoch) -> store.inspect(client, epoch, row), this::showTask);
    }

    /** One process-wide cleanup; no Activity or Task is retained. */
    static final class ReferenceClipboard {
        private static final Handler timer = new Handler(android.os.Looper.getMainLooper());
        private static Runnable pending;
        private static final String OWNER = "dev.khor.reference-owner";
        static boolean copy(android.content.Context context, String text) {
            try {
                android.content.ClipboardManager clipboard = context.getApplicationContext()
                        .getSystemService(android.content.ClipboardManager.class);
                if (clipboard == null) return false;
                String token = java.util.UUID.randomUUID().toString();
                android.content.ClipData clip = android.content.ClipData.newPlainText("Khor 任务引用", text);
                android.os.PersistableBundle extras = new android.os.PersistableBundle();
                extras.putBoolean("android.content.extra.IS_SENSITIVE", true);
                extras.putString(OWNER, token);
                clip.getDescription().setExtras(extras);
                clipboard.setPrimaryClip(clip);
                android.content.ClipDescription written = clipboard.getPrimaryClipDescription();
                if (pending != null) timer.removeCallbacks(pending);
                pending = null;
                if (written == null || written.getExtras() == null
                        || !ClipboardOwnership.matches(token, written.getTimestamp(),
                                written.getExtras().getString(OWNER), written.getTimestamp())) return false;
                long stamp = written.getTimestamp();
                pending = () -> {
                    pending = null;
                    try {
                        android.content.ClipDescription current = clipboard.getPrimaryClipDescription();
                        if (current != null && current.getExtras() != null
                                && ClipboardOwnership.matches(token, stamp, current.getExtras().getString(OWNER), current.getTimestamp()))
                            clipboard.clearPrimaryClip();
                    } catch (RuntimeException unavailable) { /* System may refuse background access. */ }
                };
                timer.postDelayed(pending, 60_000);
                return true;
            } catch (RuntimeException unavailable) { return false; /* Retain the current page. */ }
        }
    }

    private void showTask(MobileTask.State task) {
        shownStore = tasks;
        shownTask = task;
        returnTo = () -> inspect(task.locator);
        page("任务", this::taskList);
        note("版本 " + task.revision + " · " + MobileTask.phase(task.response), task.locator.optString("label"));
        note("任务库 ID", task.ref.optString("store"));
        note("任务 ID", task.ref.optString("task"));
        action("刷新任务", returnTo);
        note("复制引用不授予访问", "约 60 秒后尝试清除；后台可能延迟，系统同步取决于设备设置");
        action("复制任务引用", () -> {
            MobileTask origin = tasks;
            perform("正在核实任务引用", (client, epoch) -> origin.inspect(client, epoch, task.locator), verified -> {
                if (tasks != origin) return;
                JSONObject ref = verified.ref;
                if (!origin.selected.optString("node").equals(ref.optString("node"))) return;
                for (String key : new String[]{"node", "store", "task"}) {
                    if (ref.optString(key).isEmpty() || !task.ref.optString(key).equals(ref.optString(key))) return;
                }
                // Copy the three-field locator only, never the task response or grants.
                String text = fields("node", ref.optString("node"), "store", ref.optString("store"),
                        "task", ref.optString("task")).toString();
                status(ReferenceClipboard.copy(getApplicationContext(), text)
                        ? "任务引用已复制" : "暂时无法复制任务引用");
            });
        });
        MobileTask store = tasks;
        if (task.receipt != null) {
            note("原执行记录", task.receipt.optString("id"));
            note("原操作 " + task.receipt.optString("operation"), "版本 " + task.receipt.optLong("revision")
                    + " · " + task.receipt.optString("phase") + " · 成果 " + task.receipt.optInt("artifacts"));
        } else if (!task.locator.isNull("attempt")) {
            note("原执行结果待核实", "刷新只查询原请求，不会重发执行。");
        }
        if (store.canContinueArtifacts(task)) action("查看原任务成果", () -> showArtifacts(store, task));
        if (store.canExecute(task)) action("选择执行出口", () -> chooseExecution(store, task));
        if (!task.locator.isNull("attempt")) {
            status("按原请求查询执行；不会重新绑定或打开终端");
            return;
        }
        if (task.denied) status("当前任务仍可查看，终端权限已失效");
        else if (task.binding != null) action("打开终端", () -> {
            shell = new ShellScreen(this, store, task, () -> {
                releaseShell();
                inspect(task.locator);
            });
            shell.start();
        });
        else if (store.selected.optBoolean("write")) action("绑定当前终端", () ->
                confirm("绑定终端到当前版本？", store.selected.optString("session"), "绑定", () ->
                        perform("正在绑定终端", (client, epoch) -> store.bind(client, epoch, task),
                                this::showTask, code -> status("绑定结果待核实，请刷新原任务"))));
        else status("绑定终端需要控制权限");
    }
    private void chooseExecution(MobileTask store, MobileTask.State task) {
        long preview = MobileClient.epoch();
        perform("正在读取执行出口", (client, epoch) -> store.routes(client, epoch, task), routes -> {
            if (tasks != store || MobileClient.epoch() != preview) return;
            page("选择执行出口", () -> showTask(task));
            if (routes.isEmpty()) note("当前没有授权的出口", "刷新原任务后重新选择");
            for (JSONObject route : routes) action(route.optString("resource") + " → "
                    + route.optJSONObject("exit").optString("resource"), () -> {
                if (tasks != store || MobileClient.epoch() != preview) return;
                prompt("由执行设备继续任务", "执行设备 " + store.selected.optString("node")
                        + "。将创建新版本并发起一次 GET；离开手机后仍由执行设备继续。",
                        new String[]{"HTTP 路径"}, new String[]{"/"}, input -> {
                            if (tasks != store || MobileClient.epoch() != preview) {
                                status("连接已变化，请重新选择执行出口"); return;
                            }
                            if (!MobileTask.validPath(input[0])) {
                                status("请输入合法的单斜线 HTTP 路径"); return;
                            }
                            confirm("确认创建版本并执行？", route.optString("resource") + "\n" + input[0],
                                    "创建版本并执行", () -> {
                                        if (tasks != store || MobileClient.epoch() != preview) return;
                                        returnTo = () -> inspect(task.locator);
                                        perform("正在交给执行设备", (client, epoch) -> {
                                            require(epoch == preview);
                                            return store.execute(client, epoch, task, route, input[0]);
                                        }, this::showTask, code -> {
                                            showTask(task);
                                            status("执行结果待核实，刷新只查询原请求，不会重发。");
                                        });
                                    });
                        });
            });
        });
    }

    private void showArtifacts(MobileTask store, MobileTask.State task) {
        // Read failures keep the current Task and Session. Only a confirmed
        // response for this original page can create the metadata view.
        perform("正在核实原任务成果", (client, epoch) -> store.artifacts(client, epoch, task), artifacts -> {
            if (tasks != store) return;
            returnTo = () -> showArtifacts(store, task);
            page("原任务成果", () -> showTask(task));
            note(task.locator.optString("label"), "原执行 " + task.receipt.optString("id"));
            action("刷新原成果", returnTo);
            for (JSONObject artifact : artifacts) {
                JSONObject ref = artifact.optJSONObject("reference");
                note("http_response".equals(artifact.optString("kind")) ? "HTTP 响应" : "文本报告",
                        "版本 " + artifact.optLong("task_revision") + " · " + artifact.optLong("byte_len")
                                + " 字节\n" + ref.optString("artifact") + "\n" + ref.optString("version"));
            }
            note("尚无可准备的目标", "当前版本没有可发现的生产发布目标；不会借用执行出口或授予新权限。");
        });
    }

}
