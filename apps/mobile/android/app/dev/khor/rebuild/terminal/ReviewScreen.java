package dev.khor.rebuild.terminal;

import android.os.SystemClock;
import java.text.DateFormat;
import java.util.Date;
import org.json.JSONObject;
import static dev.khor.rebuild.terminal.MobileTask.fields;
import static dev.khor.rebuild.terminal.MobileTask.require;

/** One immutable review. Leaving the page invalidates its confirmation. */
final class ReviewScreen {
    private final WorkbenchActivity screen;
    private final Endpoint target;
    private final Runnable back;
    private final String latest;
    private long version;

    ReviewScreen(WorkbenchActivity screen, Endpoint target, Runnable back) {
        this.screen = screen;
        this.target = target;
        this.back = () -> { version++; back.run(); };
        this.latest = "review:" + target.actor + ":" + target.node;
    }

    void first() {
        String last = screen.journal.getString(latest, "");
        if (last.matches("[0-9a-f]{64}:[0-9a-f]{64}")) {
            String[] ids = last.split(":");
            load(fields("op", "status", "manifest", ids[0], "request", ids[1]), false);
        } else inbox(null);
    }

    private void inbox(String after) {
        load(fields("op", "inbox", "after", after), false);
    }

    private static JSONObject check(JSONObject row) {
        return fields("op", "status", "manifest", row.optString("manifest"), "request", row.optString("request"));
    }

    private String sent(JSONObject row) {
        return latest + ":" + row.optString("request");
    }

    private void load(JSONObject action, boolean answer) {
        long ticket = ++version;
        long began = SystemClock.elapsedRealtime();
        JSONObject query = answer ? check(action) : action;
        screen.restore(() -> load(query, false));
        screen.page("审批", back);
        screen.perform(answer ? "正在提交决定" : "正在核实审批", (client, ignored) -> {
            if (answer) {
                require(!screen.journal.contains(sent(action)));
                String id = action.getString("manifest") + ":" + action.getString("request");
                // Durable before the network operation. A lost reply is
                // reconciled with Status only, including after process death.
                require(screen.journal.edit().putBoolean(sent(action), true).putString(latest, id).commit());
            }
            return client.directory(target.query("review").put("query", action), target.publicRelay, target.publicRelayMode);
        }, result -> {
            if (ticket != version) return;
            String state = result.optString("state");
            if (!"confirmed".equals(state)) {
                String message = "暂时无法核实";
                if ("unsupported".equals(state)) message = "执行设备不支持审批";
                if ("denied".equals(state)) message = "审批权限已失效";
                if ("rejected".equals(state)) message = "请求已更新，请重新核实";
                unavailable(message, query);
                return;
            }
            JSONObject row = result.optJSONObject("entry");
            if (row == null) {
                unavailable("暂无审批", query);
                return;
            }
            show(ticket, began, row);
        }, error -> unavailable("暂时无法核实，将仅查询原请求", query));
    }

    private void unavailable(String reason, JSONObject query) {
        screen.page("审批", back);
        screen.note("当前状态", reason);
        screen.action("刷新", () -> load(query, false));
        if (!"inbox".equals(query.optString("op")) || !query.isNull("after"))
            screen.action("查看审批列表", () -> inbox(null));
    }

    private void show(long ticket, long began, JSONObject item) {
        JSONObject query = check(item);
        screen.restore(() -> load(query, false));
        long expires = item.optLong("until");
        long remaining = expires - item.optLong("checked_at");
        long deadline = began + remaining * 1000;
        JSONObject artifact = item.optJSONObject("artifact");
        JSONObject task = artifact == null ? null : artifact.optJSONObject("task");
        JSONObject destination = item.optJSONObject("target");
        JSONObject outcome = item.optJSONObject("outcome");
        if (destination == null || outcome == null || task == null || !target.node.equals(task.optString("node"))
                || !"fixture_publish".equals(destination.optString("capability"))) {
            unavailable("此操作暂不支持审批", query);
            return;
        }
        if (remaining <= 0 || deadline <= SystemClock.elapsedRealtime()) {
            unavailable("审批已过期", query);
            return;
        }
        String result = outcome.optString("state");
        boolean submitted = screen.journal.contains(sent(item));
        boolean pending = "pending".equals(result) && !submitted && item.optBoolean("applicable");
        String message = "等待核实原请求";
        if (pending) message = "待审批";
        if ("approved".equals(result)) message = item.optBoolean("applicable") ? "已批准" : "批准已失效";
        if ("declined".equals(result)) message = "已拒绝";
        screen.page("审批", back);
        screen.note("隔离测试发布 · " + message, "只记录你的决定，不会自动发布。");
        screen.note("任务 · 版本 " + item.optLong("revision"), task.optString("task"));
        screen.note("审批截止", DateFormat.getDateTimeInstance().format(new Date(expires * 1000)));
        screen.note("目标 · " + destination.optString("resource"), destination.optString("node"));
        screen.note("目标代次", destination.optString("generation"));
        screen.note("产物 SHA-256 · " + item.optLong("byte_len") + " 字节", item.optString("content_digest"));
        screen.note("产物版本", artifact.optString("version"));
        screen.note("任务权威设备", target.node);
        screen.note("操作", item.optString("operation"));
        screen.note("审批请求", item.optString("request"));
        if (pending) {
            screen.action("批准", () -> answer(ticket, deadline, item, true));
            screen.action("拒绝", () -> answer(ticket, deadline, item, false));
        }
        screen.action("核实原请求", () -> load(query, false));
        screen.action("下一项", () -> inbox(item.optString("manifest")));
        screen.main.postDelayed(() -> {
            if (ticket == version && screen.reviewing(this)) {
                version++;
                unavailable("审批期限已到，请刷新核实", query);
            }
        }, deadline - SystemClock.elapsedRealtime());
    }

    private void answer(long ticket, long deadline, JSONObject item, boolean yes) {
        screen.confirm(yes ? "批准本次隔离测试发布？" : "拒绝本次请求？",
                "仅限当前版本和目标，不会自动发布。\n" + item.optString("content_digest"), yes ? "批准" : "拒绝", () -> {
            if (ticket != version || !screen.reviewing(this) || SystemClock.elapsedRealtime() >= deadline
                    || screen.journal.contains(sent(item))) return;
            load(fields("op", "answer", "manifest", item.optString("manifest"),
                    "request", item.optString("request"), "approve", yes), true);
        });
    }
}
