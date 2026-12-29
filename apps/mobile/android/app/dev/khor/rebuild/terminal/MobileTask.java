package dev.khor.rebuild.terminal;

import android.content.SharedPreferences;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Local locators only. Both peers recheck authorization on every transport call. */
final class MobileTask {
    private final SharedPreferences journal;
    final JSONObject selected;
    final String publicRelay, publicRelayMode;
    private static final String KEY = "task-locators-v1";

    MobileTask(SharedPreferences journal, JSONObject selection, String publicRelay) {
        this(journal, selection, publicRelay, null);
    }

    MobileTask(SharedPreferences journal, JSONObject selection, String publicRelay, String publicRelayMode) {
        this.publicRelayMode = publicRelayMode;
        this.publicRelay = publicRelay;
        this.journal = journal;
        this.selected = selection;
    }

    static JSONObject fields(Object... args) {
        JSONObject value = new JSONObject();
        try {
            for (int i = 0; i < args.length; i += 2) value.put((String)args[i], args[i + 1]);
        } catch (JSONException malformed) {
            throw new IllegalArgumentException("invalid packet");
        }
        return value;
    }

    static void require(boolean valid) throws MobileClient.Failure {
        if (!valid) throw new MobileClient.Failure(MobileClient.STALE);
    }

    private static boolean same(JSONObject a, JSONObject b, String... keys) {
        if (a == null || b == null) return false;
        for (String key : keys) {
            if (a.isNull(key) || !a.optString(key).equals(b.optString(key))) return false;
        }
        return true;
    }

    static String phase(JSONObject response) {
        String stage = response.isNull("latest_run") ? response.optString("phase") : response.optString("latest_run");
        switch (stage) {
            case "draft": return "草稿";
            case "ready": return "就绪";
            case "running":
            case "working": return "执行中";
            case "pending": return "等待执行";
            case "results": return "已有结果";
            case "blocked": return "受阻";
            case "completed": return "已完成";
            case "denied": return "执行被拒绝";
            case "failed": return "执行失败";
            default: return "待核实";
        }
    }

    static final class State {
        final JSONObject locator, response, ref, binding, receipt;
        final long revision;
        final boolean denied;

        State(JSONObject selection, JSONObject saved, JSONObject value) throws Exception {
            locator = saved;
            response = value;
            ref = value.getJSONObject("task");
            binding = value.optJSONObject("binding");
            revision = value.getLong("revision");
            denied = value.getBoolean("terminal_denied");
            JSONObject execution = value.optJSONObject("detached");
            receipt = execution == null ? null : execution.optJSONObject("receipt");
            if (!saved.isNull("attempt")) {
                JSONObject attempt = saved.getJSONObject("attempt");
                require(binding == null && attempt.getLong("revision") == 2 && attempt.getLong("operation") > 0);
                if (receipt != null) require(!receipt.getString("id").isEmpty()
                        && receipt.getLong("revision") == attempt.getLong("revision")
                        && receipt.getString("operation").equals(Long.toString(attempt.getLong("operation")))
                        && receipt.getInt("artifacts") >= 0 && receipt.getInt("artifacts") <= 8);
            }
            require(revision > 0 && !ref.getString("task").isEmpty() && !value.isNull("phase")
                    && same(saved, selection, "actor", "node", "session", "generation")
                    && same(value, saved, "store") && same(ref, saved, "store", "node")
                    && (saved.isNull("ref") || same(ref, saved.getJSONObject("ref"), "node", "store", "task")));
            if (binding != null) {
                require(!denied && same(selection, binding, "node", "session", "generation")
                        && revision == binding.getLong("revision")
                        && same(ref, binding.getJSONObject("task"), "node", "store", "task"));
            }
            saved.put("ref", ref);
        }
    }

    private JSONArray all() throws JSONException {
        return new JSONArray(journal.getString(KEY, "[]"));
    }

    List<JSONObject> entries() throws Exception {
        JSONArray entries = all();
        List<JSONObject> matches = new ArrayList<>();
        for (int i = 0; i < entries.length(); i++) {
            JSONObject row = entries.getJSONObject(i);
            if (same(selected, row, "actor", "node", "session", "generation")) matches.add(row);
        }
        return matches;
    }

    private void save(JSONObject item) throws Exception {
        JSONArray previous = all(), updated = new JSONArray().put(item);
        for (int i = 0; i < previous.length(); i++) {
            JSONObject row = previous.getJSONObject(i);
            if (!same(row, item, "request")) updated.put(row);
        }
        String data = updated.toString();
        if (data.getBytes(StandardCharsets.UTF_8).length > 1024 * 1024
                || !journal.edit().putString(KEY, data).commit()) throw new IOException("journal full");
    }

    private JSONObject entry(String title, String store) throws JSONException {
        return fields("actor", selected.getString("actor"), "node", selected.getString("node"),
                "session", selected.getString("session"), "generation", selected.getString("generation"),
                "label", title, "store", store, "request", UUID.randomUUID().toString());
    }

    State create(MobileClient client, long epoch, String goal) throws Exception {
        require(!goal.isEmpty() && goal.getBytes(StandardCharsets.UTF_8).length <= 512);
        String store = client.task(selected, epoch, fields("op", "info"), publicRelay, publicRelayMode).getString("store");
        JSONObject row = entry(goal, store).put("created_here", true);
        // Persist a unique request before sending. Even a lost reply can only
        // lead to Lookup, never another Submit under this request.
        save(row);
        JSONObject action = fields("op", "submit", "goal", goal, "store", store, "request", row.getString("request"));
        State result = new State(selected, row, client.task(selected, epoch, action, publicRelay, publicRelayMode));
        save(row);
        return result;
    }

    State find(MobileClient client, long epoch, String store, String id) throws Exception {
        JSONObject ref = fields("node", selected.getString("node"), "store", store, "task", id);
        for (JSONObject row : entries()) {
            if (same(ref, row.optJSONObject("ref"), "node", "store", "task"))
                return inspect(client, epoch, row);
        }
        JSONObject row = entry(id, store).put("ref", ref);
        State result = inspect(client, epoch, row);
        save(row);
        return result;
    }

    State inspect(MobileClient client, long epoch, JSONObject saved) throws Exception {
        require(same(selected, saved, "actor", "node", "session", "generation"));
        JSONObject row = new JSONObject(saved.toString());
        for (JSONObject known : entries()) {
            if (same(saved, known, "request", "store")) { row = known; break; }
        }
        boolean lookup = row.isNull("ref");
        JSONObject attempt = row.optJSONObject("attempt");
        JSONObject action = attempt != null
                ? fields("op", "detached", "command", fields("kind", "receipt", "task", row.getJSONObject("ref"), "attempt", attempt))
                : lookup
                ? fields("op", "lookup", "store", row.getString("store"), "request", row.getString("request"))
                : fields("op", "inspect", "task", row.getJSONObject("ref"));
        State result = new State(selected, row, client.task(selected, epoch, action, publicRelay, publicRelayMode));
        if (lookup) save(row);
        return result;
    }

    State bind(MobileClient client, long epoch, State before) throws Exception {
        require(selected.getBoolean("write") && !before.denied && before.binding == null
                && before.locator.isNull("attempt") && "draft".equals(before.response.optString("phase")));
        JSONObject action = fields("op", "bind", "task", before.ref, "revision", before.revision);
        State result = new State(selected, new JSONObject(before.locator.toString()), client.task(selected, epoch, action, publicRelay, publicRelayMode));
        require(result.binding != null && before.revision == result.revision);
        return result;
    }
    boolean canExecute(State state) {
        return state.locator.optBoolean("created_here") && state.locator.isNull("attempt")
                && selected.optBoolean("write") && !state.denied && state.binding != null
                && state.revision == 1 && "draft".equals(state.response.optString("phase"));
    }

    private JSONObject draft(State state) throws Exception {
        require(canExecute(state));
        boolean current = false;
        for (JSONObject row : entries()) {
            if (same(row, state.locator, "request", "store") && row.optBoolean("created_here")
                    && row.isNull("attempt") && same(row.optJSONObject("ref"), state.ref, "node", "store", "task")) current = true;
        }
        require(current);
        return fields("task", state.ref, "revision", state.revision, "origin", state.locator.getString("request"));
    }

    List<JSONObject> routes(MobileClient client, long epoch, State state) throws Exception {
        JSONObject original = draft(state);
        List<JSONObject> result = new ArrayList<>();
        java.util.HashSet<String> names = new java.util.HashSet<>();
        while (true) {
            JSONObject response = client.task(selected, epoch, fields("op", "detached", "command",
                    fields("kind", "choices", "draft", original, "offset", result.size())), publicRelay, publicRelayMode);
            State current = new State(selected, new JSONObject(state.locator.toString()), response);
            require(current.revision == state.revision && same(current.binding, state.binding, "node", "session", "generation"));
            JSONObject page = response.getJSONObject("detached");
            JSONArray choices = page.getJSONArray("choices");
            for (int i = 0; i < choices.length(); i++) {
                JSONObject route = choices.getJSONObject(i);
                require(selected.getString("node").equals(route.getString("node")) && names.add(route.getString("resource")));
                result.add(route);
            }
            require(result.size() <= 16);
            if (page.isNull("next")) return result;
            require(choices.length() > 0 && page.getInt("next") == result.size() && result.size() < 16);
        }
    }

    static boolean validPath(String path) {
        if (!path.startsWith("/") || path.startsWith("//") || path.length() > 1024) return false;
        for (int i = 0; i < path.length(); i++) {
            char item = path.charAt(i);
            if (item < 33 || item > 126 || item == '#' || item == '\\') return false;
        }
        return true;
    }

    State execute(MobileClient client, long epoch, State state, JSONObject route, String path) throws Exception {
        JSONObject original = draft(state);
        require(validPath(path) && selected.getString("node").equals(route.getString("node")));
        long operation = Math.max(1, System.currentTimeMillis());
        JSONArray previous = all();
        for (int i = 0; i < previous.length(); i++) {
            JSONObject attempt = previous.getJSONObject(i).optJSONObject("attempt");
            if (attempt != null) {
                long old = attempt.getLong("operation");
                require(old > 0 && old < Long.MAX_VALUE);
                operation = Math.max(operation, old + 1);
            }
        }
        JSONObject row = new JSONObject(state.locator.toString());
        JSONObject attempt = fields("request", UUID.randomUUID().toString(), "revision", 2, "operation", operation);
        row.put("attempt", attempt);
        // Persist the locator before one Start. The path and route are never journaled.
        save(row);
        JSONObject response = client.task(selected, epoch, fields("op", "detached", "command",
                fields("kind", "start", "draft", original, "attempt", attempt,
                        "goal", row.getString("label"), "route", route, "path", path)), publicRelay, publicRelayMode);
        return new State(selected, row, response);
    }

    boolean canContinueArtifacts(State state) {
        return state.locator.optBoolean("created_here") && state.receipt != null
                && "completed".equals(state.receipt.optString("phase"))
                && "completed".equals(state.response.optString("latest_run"))
                && state.revision == 2 && state.locator.optJSONObject("attempt") != null;
    }

    List<JSONObject> artifacts(MobileClient client, long epoch, State state) throws Exception {
        require(canContinueArtifacts(state));
        JSONObject original = fields("task", state.ref, "origin", state.locator.getString("request"),
                "run", state.receipt.getString("id"), "attempt", state.locator.getJSONObject("attempt"));
        List<JSONObject> result = new ArrayList<>();
        java.util.HashSet<String> names = new java.util.HashSet<>();
        while (true) {
            JSONObject response = client.task(selected, epoch, fields("op", "creator", "command",
                    fields("kind", "choices", "original", original, "offset", result.size())), publicRelay, publicRelayMode);
            require(same(state.ref, response.getJSONObject("task"), "node", "store", "task") && response.getLong("revision") == state.revision);
            JSONObject page = response.getJSONObject("creator");
            require(page.getString("run").equals(original.getString("run")));
            JSONArray choices = page.getJSONArray("artifacts");
            for (int i = 0; i < choices.length(); i++) {
                JSONObject artifact = choices.getJSONObject(i), ref = artifact.getJSONObject("reference");
                require(same(ref.getJSONObject("task"), state.ref, "node", "store", "task")
                        && artifact.getString("run").equals(original.getString("run"))
                        && artifact.getLong("task_revision") == state.revision && names.add(ref.getString("artifact")));
                result.add(artifact);
            }
            require(result.size() <= 8);
            if (page.isNull("next")) return result;
            require(choices.length() > 0 && page.getInt("next") == result.size() && result.size() < 8);
        }
    }

    static List<JSONObject> deliveries(SharedPreferences journal, String actor, String node) throws Exception {
        JSONArray rows = new JSONArray(journal.getString(KEY, "[]"));
        List<JSONObject> result = new ArrayList<>();
        for (int i = 0; i < rows.length(); i++) {
            JSONObject row = rows.getJSONObject(i);
            if (actor.equals(row.optString("actor")) && node.equals(row.optString("node"))) result.add(row);
        }
        return result;
    }

}
