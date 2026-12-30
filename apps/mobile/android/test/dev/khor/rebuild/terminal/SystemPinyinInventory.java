package dev.khor.rebuild.terminal;

import android.app.Instrumentation;
import android.content.Context;
import android.content.pm.ApplicationInfo;
import android.os.Bundle;
import android.provider.Settings;
import android.view.inputmethod.InputMethodInfo;
import android.view.inputmethod.InputMethodManager;
import android.view.inputmethod.InputMethodSubtype;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.Locale;
import org.json.JSONObject;

/** Test-only public metadata. No UI/input/history/network/settings writes. */
public final class SystemPinyinInventory extends Instrumentation {
    private static boolean chinese(InputMethodSubtype subtype) {
        if (subtype == null || !"keyboard".equals(subtype.getMode())) return false;
        String tag = subtype.getLanguageTag();
        if (tag == null || tag.isEmpty()) tag = subtype.getLocale().replace('_', '-');
        return "zh".equals(Locale.forLanguageTag(tag).getLanguage());
    }

    @Override public void onCreate(Bundle arguments) { super.onCreate(arguments); start(); }

    @Override public void onStart() {
        try {
            Context context = getTargetContext();
            InputMethodManager manager = context.getSystemService(InputMethodManager.class);
            String selected = Settings.Secure.getString(context.getContentResolver(), Settings.Secure.DEFAULT_INPUT_METHOD);
            List<InputMethodInfo> methods = manager.getInputMethodList();
            boolean complete = methods != null && methods.size() <= 64;
            InputMethodInfo current = null;
            int matches = 0;
            if (complete) for (InputMethodInfo method : methods) {
                if (method.getId().equals(selected)) { current = method; matches++; }
            }
            boolean known = matches == 1;
            boolean system = known && (current.getServiceInfo().applicationInfo.flags & ApplicationInfo.FLAG_SYSTEM) != 0;
            String engine = !known ? "unknown" : "com.google.android.inputmethod.latin".equals(current.getPackageName())
                    ? "gboard" : "com.android.inputmethod.latin".equals(current.getPackageName()) ? "aosp-latin" : "other-system";
            boolean declared = false, enabled = false;
            if (known) {
                int count = current.getSubtypeCount();
                complete &= count <= 256;
                if (count <= 256) for (int i = 0; i < count; i++) declared |= chinese(current.getSubtypeAt(i));
                List<InputMethodSubtype> active = manager.getEnabledInputMethodSubtypeList(current, true);
                complete &= active != null && active.size() <= 256;
                if (active != null && active.size() <= 256) for (InputMethodSubtype subtype : active) enabled |= chinese(subtype);
            }
            InputMethodSubtype active = manager.getCurrentInputMethodSubtype();
            JSONObject result = new JSONObject().put("schema", 1).put("engine", engine)
                    .put("selected_known", known).put("selected_preinstalled", system)
                    .put("inventory_complete", complete).put("chinese_keyboard_declared", declared)
                    .put("chinese_keyboard_enabled", enabled).put("current_subtype_known", active != null)
                    .put("current_subtype_chinese", chinese(active));
            // This is metadata only. A language declaration proves neither an
            // offline lexicon nor Pinyin layout/candidates or an actual commit.
            byte[] bytes = result.toString().getBytes(StandardCharsets.UTF_8);
            try (java.io.FileOutputStream output = context.openFileOutput("system-pinyin-inventory.json", Context.MODE_PRIVATE)) {
                output.write(bytes);
            }
            finish(0, new Bundle());
        } catch (Exception failure) {
            // No exception message, IME ID, subtype tag, extras or user text.
            finish(1, new Bundle());
        }
    }
}
