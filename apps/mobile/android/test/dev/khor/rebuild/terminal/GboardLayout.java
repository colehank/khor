package dev.khor.rebuild.terminal;

import java.util.ArrayList;
import java.util.List;

/** Test-only observed geometry. No Android dependency, generated tap points or retained labels. */
final class GboardLayout {
    static final String[] ROWS = {"qwertyuiop", "asdfghjkl", "zxcvbnm"};
    static final class Key {
        final int token, left, top, right, bottom;
        final boolean upper;
        Key(int token, boolean upper, int left, int top, int right, int bottom) {
            this.token = token; this.upper = upper;
            this.left = left; this.top = top; this.right = right; this.bottom = bottom;
        }
        double x() { return (left + right) / 2.0; }
        double y() { return (top + bottom) / 2.0; }
        double width() { return right - left; }
        double height() { return bottom - top; }
        boolean overlaps(Key other) {
            return Math.max(left, other.left) < Math.min(right, other.right) &&
                    Math.max(top, other.top) < Math.min(bottom, other.bottom);
        }
    }
    static final class Result {
        final int[] matched = new int[3], rows = new int[3];
        int layouts;
        String status = "qwerty-incomplete", space = "unknown", letterCase = "unknown";
        Key[] keys;
    }
    private static final class Row {
        final Key[] keys;
        final double step;
        Row(Key[] keys, double step) { this.keys = keys; this.step = step; }
    }
    private GboardLayout() {}

    // Inspect only public labels on eligible nodes of the current IME. Unknown
    // CharSequences are compared then discarded, never converted to Strings.
    static int token(CharSequence value) {
        if (value == null) return -1;
        if (value.length() == 1) {
            char c = value.charAt(0);
            if (c >= 'a' && c <= 'z') return c - 'a';
            if (c >= 'A' && c <= 'Z') return c - 'A';
            if (c == ' ') return 26;
        }
        if (equal(value, "space") || equal(value, "spacebar")) return 26;
        // Explicitly supported en-US configuration only; geometry must prove
        // this is the unique wide bar below the three letter rows.
        if (equal(value, "English (US)") || equal(value, "English (United States)")) return 27;
        return -1;
    }
    private static boolean equal(CharSequence value, String fixed) {
        if (value.length() != fixed.length()) return false;
        for (int i = 0; i < fixed.length(); i++)
            if (value.charAt(i) > 127 || Character.toLowerCase(value.charAt(i)) != Character.toLowerCase(fixed.charAt(i))) return false;
        return true;
    }
    static boolean upper(CharSequence value) {
        return value != null && value.length() == 1 && value.charAt(0) >= 'A' && value.charAt(0) <= 'Z';
    }
    private static boolean near(double value, double target, double tolerance) {
        return Math.abs(value - target) <= tolerance;
    }
    private static List<Row> rows(String letters, List<List<Key>> byToken, Result result, int index) {
        List<Row> found = new ArrayList<>();
        for (Key first : byToken.get(letters.charAt(0) - 'a')) {
            for (Key second : byToken.get(letters.charAt(1) - 'a')) {
                double step = second.x() - first.x(), height = first.height();
                if (step <= 0 || height <= 0 || step < height * .45 || step > height * 2) continue;
                Key[] row = new Key[letters.length()];
                int matched = 0;
                boolean ambiguous = false;
                for (int i = 0; i < letters.length(); i++) {
                    Key chosen = null;
                    for (Key key : byToken.get(letters.charAt(i) - 'a')) {
                        if (near(key.x(), first.x() + i * step, step * .16) &&
                                near(key.y(), first.y(), height * .16) &&
                                key.width() >= step * .5 && key.width() <= step * 1.2 &&
                                near(key.height(), height, height * .25)) {
                            if (chosen != null) { ambiguous = true; break; }
                            chosen = key;
                        }
                    }
                    if (chosen != null) matched++;
                    row[i] = chosen;
                }
                result.matched[index] = Math.max(result.matched[index], matched);
                if (matched == letters.length()) {
                    if (ambiguous) { result.status = "qwerty-ambiguous"; return found; }
                    boolean overlap = false;
                    for (int i = 1; i < row.length; i++) overlap |= row[i - 1].overlaps(row[i]);
                    if (!overlap) found.add(new Row(row, step));
                }
                if (found.size() > 8) { result.status = "qwerty-ambiguous"; return found; }
            }
        }
        result.rows[index] = found.size();
        return found;
    }
    static boolean fitsWindow(Result result, int left, int top, int right, int bottom) {
        if (!result.status.equals("qwerty-ready") || right <= left || bottom <= top) return false;
        // Support the normal full-width en-US keyboard, not a tiny toolbar,
        // floating/one-handed layout, candidate strip or an inferred grid.
        Key q = result.keys['q' - 'a'], p = result.keys['p' - 'a'];
        if (p.right - q.left < (right - left) * .75) return false;
        for (Key key : result.keys)
            if (key.left < left || key.top < top || key.right > right || key.bottom > bottom) return false;
        return true;
    }

    static Result find(List<Key> observations) {
        Result result = new Result();
        List<List<Key>> tokens = new ArrayList<>();
        for (int i = 0; i < 28; i++) tokens.add(new ArrayList<>());
        if (observations.size() > 128) { result.status = "qwerty-ambiguous"; return result; }
        for (Key key : observations) {
            if (key.token < 0 || key.token >= 28 || key.left < 0 || key.top < 0 ||
                    key.right > 16384 || key.bottom > 16384 || key.width() <= 0 || key.height() <= 0) {
                result.status = "qwerty-invalid-bounds"; return result;
            }
            tokens.get(key.token).add(key);
            if (tokens.get(key.token).size() > 8) { result.status = "qwerty-ambiguous"; return result; }
        }
        List<List<Row>> rows = new ArrayList<>();
        for (int i = 0; i < 3; i++) {
            rows.add(rows(ROWS[i], tokens, result, i));
            if (result.status.equals("qwerty-ambiguous")) return result;
        }
        for (int count : result.rows) if (count > 1) { result.status = "qwerty-ambiguous"; return result; }
        List<Key> spaces = new ArrayList<>(tokens.get(26));
        spaces.addAll(tokens.get(27));
        for (Row top : rows.get(0)) for (Row middle : rows.get(1)) for (Row base : rows.get(2)) {
            double step = top.step, height = top.keys[0].height();
            if (!near(middle.step, step, step * .15) || !near(base.step, step, step * .15) ||
                    !near(middle.keys[0].x() - top.keys[0].x(), step * .5, step * .3) ||
                    !near(base.keys[0].x() - middle.keys[0].x(), step, step * .35)) continue;
            double firstGap = middle.keys[0].y() - top.keys[0].y();
            double secondGap = base.keys[0].y() - middle.keys[0].y();
            if (firstGap < height * .65 || firstGap > height * 1.8 ||
                    !near(firstGap, secondGap, height * .25)) continue;
            for (Key space : spaces) {
                double gap = space.y() - base.keys[0].y();
                if (!near(gap, firstGap, height * .35) || space.width() < step * 2.5 ||
                        space.width() > step * 8 || !near(space.height(), height, height * .35) ||
                        !near(space.x(), (top.keys[0].x() + top.keys[9].x()) / 2, step * 1.5)) continue;
                Key[] complete = new Key[27];
                for (int r = 0; r < 3; r++) for (int i = 0; i < ROWS[r].length(); i++)
                    complete[ROWS[r].charAt(i) - 'a'] = (r == 0 ? top : r == 1 ? middle : base).keys[i];
                complete[26] = space;
                boolean overlap = false, lower = false, upper = false;
                for (int i = 0; i < complete.length; i++) {
                    if (i < 26) { upper |= complete[i].upper; lower |= !complete[i].upper; }
                    for (int j = 0; j < i; j++) overlap |= complete[i].overlaps(complete[j]);
                }
                // A known-token candidate or overlay must not cover any real
                // key either. Extra tokens above the rows remain harmless.
                for (Key extra : observations) {
                    boolean selected = false;
                    for (Key key : complete) selected |= extra == key;
                    if (!selected) for (Key key : complete) overlap |= extra.overlaps(key);
                }
                if (overlap) { result.status = "qwerty-ambiguous"; return result; }
                result.layouts++;
                result.keys = complete;
                result.space = space.token == 26 ? "space-token" : "english-us-token";
                result.letterCase = upper ? lower ? "mixed" : "upper" : "lower";
            }
        }
        if (result.layouts > 1) result.status = "qwerty-ambiguous";
        else if (result.layouts == 1) result.status = result.letterCase.equals("lower") ? "qwerty-ready" : "qwerty-case-unsupported";
        return result;
    }
}
