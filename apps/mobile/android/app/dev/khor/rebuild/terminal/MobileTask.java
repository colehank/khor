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
        final JSONObject locator, response, ref, binding;
        final long revision;
        final boolean denied;

        State(JSONObject selection, JSONObject saved, JSONObject value) throws Exception {
            locator = saved;
            response = value;
            ref = value.getJSONObject("task");
            binding = value.optJSONObject("binding");
            revision = value.getLong("revision");
            denied = value.getBoolean("terminal_denied");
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
        JSONObject row = entry(goal, store);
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
        boolean lookup = row.isNull("ref");
        JSONObject action = lookup
                ? fields("op", "lookup", "store", row.getString("store"), "request", row.getString("request"))
                : fields("op", "inspect", "task", row.getJSONObject("ref"));
        State result = new State(selected, row, client.task(selected, epoch, action, publicRelay, publicRelayMode));
        if (lookup) save(row);
        return result;
    }

    State bind(MobileClient client, long epoch, State before) throws Exception {
        require(selected.getBoolean("write") && !before.denied && before.binding == null);
        JSONObject action = fields("op", "bind", "task", before.ref, "revision", before.revision);
        State result = new State(selected, new JSONObject(before.locator.toString()), client.task(selected, epoch, action, publicRelay, publicRelayMode));
        require(result.binding != null && before.revision == result.revision);
        return result;
    }
}
