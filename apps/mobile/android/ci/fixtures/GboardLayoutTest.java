package dev.khor.rebuild.terminal;

import java.util.ArrayList;
import java.util.List;

/** Synthetic geometry only. These rectangles never reach an ADB tap. */
public final class GboardLayoutTest {
    private static void require(boolean value, String fixed) {
        if (!value) throw new AssertionError(fixed);
    }
    private static List<GboardLayout.Key> layout(int dx, int dy, int scale) {
        List<GboardLayout.Key> keys = new ArrayList<>();
        for (int row = 0; row < 3; row++) {
            String letters = GboardLayout.ROWS[row];
            int indent = row == 0 ? 10 : row == 1 ? 60 : 160;
            for (int i = 0; i < letters.length(); i++) {
                int x = dx + (indent + i * 100) * scale, y = dy + (100 + row * 100) * scale;
                keys.add(new GboardLayout.Key(letters.charAt(i) - 'a', false, x, y, x + 80 * scale, y + 80 * scale));
            }
        }
        keys.add(new GboardLayout.Key(26, false, dx + 260 * scale, dy + 400 * scale, dx + 760 * scale, dy + 480 * scale));
        return keys;
    }
    private static GboardLayout.Key replace(GboardLayout.Key key, int token, boolean upper, int dx, int dy) {
        return new GboardLayout.Key(token, upper, key.left + dx, key.top + dy, key.right + dx, key.bottom + dy);
    }
    private static void rejected(List<GboardLayout.Key> keys, String fixed) {
        require(!GboardLayout.find(keys).status.equals("qwerty-ready"), fixed);
    }
    public static void main(String[] arguments) {
        for (int scale = 1; scale <= 2; scale++) {
            List<GboardLayout.Key> keys = layout(23, 17, scale);
            GboardLayout.Result result = GboardLayout.find(keys);
            require(result.status.equals("qwerty-ready") && result.layouts == 1, "complete observed rows rejected");
            for (GboardLayout.Key selected : result.keys)
                require(keys.contains(selected), "selector generated a rectangle");
        }
        GboardLayout.Result full = GboardLayout.find(layout(0, 0, 1));
        require(GboardLayout.fitsWindow(full, 0, 0, 1080, 600), "observed full-width window rejected");
        require(!GboardLayout.fitsWindow(full, 0, 0, 2160, 1200), "miniature toolbar accepted as full keyboard");
        require(!GboardLayout.fitsWindow(full, 20, 0, 1080, 600), "out-of-window key accepted");
        List<GboardLayout.Key> expanded = layout(0, 0, 1);
        for (int index : new int[]{0, 10, 19}) {
            GboardLayout.Key key = expanded.get(index);
            expanded.set(index, new GboardLayout.Key(key.token, false, Math.max(0, key.left - 60), key.top, key.right, key.bottom));
        }
        for (int index : new int[]{9, 18, 25}) {
            GboardLayout.Key key = expanded.get(index);
            expanded.set(index, new GboardLayout.Key(key.token, false, key.left, key.top, key.right + 60, key.bottom));
        }
        GboardLayout.Result edgeResult = GboardLayout.find(expanded);
        require(edgeResult.status.equals("qwerty-ready"), "real expanded edge hit regions rejected");
        require(edgeResult.keys[0] == expanded.get(10), "edge hit region was replaced by an inferred rectangle");
        require(edgeResult.rowGeometry[1][2] == 100 && edgeResult.rowGeometry[1][0] == 100,
                "edge bounds biased the observed interior grid");
        require(edgeResult.diagnosticKeys.size() == 27, "complete fixed-key geometry omitted from diagnostics");
        List<GboardLayout.Key> jitter = layout(0, 0, 1);
        for (int index : new int[]{1, 3, 5, 7, 11, 13, 15, 17, 20, 22, 24})
            jitter.set(index, replace(jitter.get(index), jitter.get(index).token, false, 3, 0));
        require(GboardLayout.find(jitter).status.equals("qwerty-ready"), "small interior rounding rejected");
        List<GboardLayout.Key> rowGap = layout(0, 0, 1);
        for (int index = 10; index < 19; index++) rowGap.set(index, replace(rowGap.get(index), rowGap.get(index).token, false, 0, 30));
        GboardLayout.Result badGap = GboardLayout.find(rowGap);
        require(!badGap.status.equals("qwerty-ready") && badGap.rejection.equals("cross-row-gap"), "row gap deviation accepted or undiagnosed");
        List<GboardLayout.Key> edgeOverlap = layout(0, 0, 1);
        edgeOverlap.set(10, new GboardLayout.Key(0, false, 0, 200, 170, 280));
        GboardLayout.Result badEdge = GboardLayout.find(edgeOverlap);
        require(!badEdge.status.equals("qwerty-ready") && badEdge.rowReasons[1].equals("overlap"), "overlapping expanded edge accepted");
        require(GboardLayout.token("a") == 0 && GboardLayout.token("A") == 0 && GboardLayout.upper("A"), "fixed alphabet tokens");
        require(GboardLayout.token("Space") == 26 && GboardLayout.token(" ") == 26 &&
                GboardLayout.token("English (US)") == 27, "supported space tokens");
        for (String unknown : new String[]{"ab", "a suggestion", "English (UK)", "Engl\u0130sh (US)", "英语", "emoji", "\u0430", "a\u200b"})
            require(GboardLayout.token(unknown) == -1, "unknown label accepted");
        List<GboardLayout.Key> keys = layout(0, 0, 1);
        // Candidate/toolbar letters above complete rows cannot replace a key.
        keys.add(new GboardLayout.Key(0, false, 100, 0, 180, 60));
        keys.add(new GboardLayout.Key(1, false, 300, 0, 380, 60));
        GboardLayout.Result candidates = GboardLayout.find(keys);
        require(candidates.keys[0].top == 200, "candidate selected instead of keyboard letter");
        require(candidates.diagnosticKeys.size() == 27, "isolated candidate tokens leaked into fixed-key report");
        for (int missing = 0; missing < 27; missing++) {
            keys = layout(0, 0, 1); keys.remove(missing);
            rejected(keys, "incomplete keyboard accepted");
        }
        keys = layout(0, 0, 1); keys.add(new GboardLayout.Key(0, false, 10, 100, 90, 180));
        rejected(keys, "known candidate overlay accepted");
        keys = layout(0, 0, 1); keys.add(keys.get(0));
        rejected(keys, "duplicate key accepted");
        keys = layout(0, 0, 1); keys.addAll(layout(0, 600, 1));
        rejected(keys, "multiple keyboards accepted");
        keys = layout(0, 0, 1);
        GboardLayout.Key first = keys.get(0), second = keys.get(1);
        keys.set(0, replace(first, second.token, false, 0, 0));
        keys.set(1, replace(second, first.token, false, 0, 0));
        rejected(keys, "wrong row order accepted");
        keys = layout(0, 0, 1); keys.set(3, replace(keys.get(3), keys.get(3).token, false, 40, 0));
        rejected(keys, "irregular key position accepted");
        keys = layout(0, 0, 1); keys.set(26, new GboardLayout.Key(27, false, 460, 400, 540, 480));
        rejected(keys, "narrow language switch accepted as space");
        keys = layout(0, 0, 1); keys.set(26, replace(keys.get(26), 26, false, 0, -300));
        rejected(keys, "candidate bar accepted as space");
        keys = layout(0, 0, 1); keys.add(new GboardLayout.Key(26, false, 260, 400, 760, 480));
        rejected(keys, "ambiguous space accepted");
        keys = layout(0, 0, 1); keys.set(0, replace(keys.get(0), keys.get(0).token, true, 0, 0));
        require(GboardLayout.find(keys).status.equals("qwerty-case-unsupported"), "mixed case accepted");
        keys = layout(0, 0, 1);
        for (int i = 0; i < 26; i++) keys.set(i, replace(keys.get(i), keys.get(i).token, true, 0, 0));
        require(GboardLayout.find(keys).status.equals("qwerty-case-unsupported"), "upper case accepted");
        keys = layout(0, 0, 1); keys.set(0, new GboardLayout.Key(16, false, -1, 100, 80, 180));
        rejected(keys, "invalid rectangle accepted");
        // Space's localized token remains valid only with this proven geometry.
        keys = layout(0, 0, 1); keys.set(26, replace(keys.get(26), 27, false, 0, 0));
        require(GboardLayout.find(keys).space.equals("english-us-token"), "supported observed English US bar rejected");
        System.out.println("Gboard observed-layout controls passed");
    }
}
