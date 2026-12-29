package dev.khor.rebuild.terminal;

import java.net.URI;
import java.net.URISyntaxException;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import java.util.function.Consumer;
import org.json.JSONArray;
import org.json.JSONObject;
import static dev.khor.rebuild.terminal.MobileTask.fields;
import static dev.khor.rebuild.terminal.MobileTask.require;

/** The address is a dial hint. Only the authenticated peer ID can authorize resources. */
final class Endpoint {
    final String actor, node, bind, hint, publicRelay;

    Endpoint(String actor, String node, String bind, String hint) {
        this(actor, node, bind, hint, null);
    }

    private Endpoint(String actor, String node, String bind, String hint, String publicRelay) {
        this.publicRelay = publicRelay;
        this.actor = actor;
        this.node = node;
        this.bind = bind;
        this.hint = hint;
    }

    // The Rust host separately validates the origin and the installed policy
    // for every directory request, Task checkout and terminal open.
    static Endpoint publicRoute(String actor, String node, String origin) {
        try {
            URI uri = new URI(origin);
            String path = uri.getRawPath();
            if (!"https".equals(uri.getScheme()) || uri.getHost() == null
                    || uri.getRawUserInfo() != null || uri.getRawQuery() != null || uri.getRawFragment() != null
                    || !"".equals(path) && !"/".equals(path) || uri.getRawAuthority().endsWith(":")
                    || uri.getPort() == 0 || uri.getPort() > 65535) return null;
            return new Endpoint(actor, node, "relay", "relay", origin);
        } catch (URISyntaxException invalid) {
            return null;
        }
    }

    void showAddress(WorkbenchActivity screen) {
        if (publicRelay == null) screen.note("对端地址", hint);
        else screen.note("公共中继", publicRelay);
    }

    JSONObject query(String op) {
        return fields("actor", actor, "node", node, "bind", bind, "hint", hint, "op", op);
    }

    JSONObject pair(String op, long proposal) {
        return fields("actor", actor, "node", node, "proposal", proposal, "op", op);
    }

    Catalog catalog(MobileClient client) throws Exception {
        Catalog result = new Catalog();
        JSONObject cursor = null;
        do {
            JSONObject packet = query("catalog");
            if (cursor != null) packet.put("cursor", cursor);
            JSONObject page = client.directory(packet, publicRelay);
            result.confirmed &= page.getBoolean("sourcesConfirmed");
            JSONArray entries = page.getJSONArray("entries");
            for (int i = 0; i < entries.length(); i++) result.rows.add(entries.getJSONObject(i));
            cursor = page.optJSONObject("next");
            require(result.rows.size() <= 1024 && (cursor == null || entries.length() > 0));
        } while (cursor != null);
        return result;
    }

    final class Catalog {
        private final List<JSONObject> rows = new ArrayList<>();
        private boolean confirmed = true;
        private JSONObject shell, file;

        private boolean selectable(JSONObject item) {
            if (!"available".equals(item.optString("availability"))) return false;
            String access = item.optString("capability");
            if ("file".equals(item.optString("kind"))) return confirmed && "read".equals(access);
            return "session".equals(item.optString("kind")) && ("view".equals(access)
                    || ("input".equals(access) && item.optBoolean("inputReady")
                    && !item.optBoolean("writerAttached", true)));
        }

        void show(WorkbenchActivity screen, Runnable back, Consumer<JSONObject> select) {
            screen.page("终端和文件", back);
            if (rows.isEmpty()) screen.note("当前授权", "暂无可用资源");
            if (!confirmed) screen.status("文件状态待核实");
            for (JSONObject item : rows) {
                boolean document = "file".equals(item.optString("kind"));
                if (!document && !"session".equals(item.optString("kind"))) continue;
                String label = document ? "文件" : "input".equals(item.optString("capability")) ? "控制" : "只读";
                String resource = item.optString("resource");
                if (!selectable(item)) {
                    screen.note(label + (item.optBoolean("writerAttached") ? " · 已有控制端" : " · 暂不可用"), resource);
                    continue;
                }
                screen.action((item == shell || item == file ? "✓  " : "") + label + "  " + resource, () -> {
                    if (document) file = file == item ? null : item;
                    else shell = shell == item ? null : item;
                    show(screen, back, select);
                });
            }
            if (shell != null) screen.action("查看任务", () -> {
                if (!rows.contains(shell) || !selectable(shell)
                        || file != null && (!rows.contains(file) || !selectable(file))) return;
                JSONObject selected = fields("actor", actor, "node", node, "bind", bind, "hint", hint,
                        "session", shell.optString("resource"), "generation", shell.optString("generation"),
                        "attachment", UUID.randomUUID().toString(), "write", "input".equals(shell.optString("capability")),
                        "file", file == null ? null : fields("resource", file.optString("resource"),
                                "generation", file.optString("generation")));
                select.accept(selected);
            });
            else screen.note("选择终端", "可选一个已授权文件，打开终端后预览。");
        }
    }
}
