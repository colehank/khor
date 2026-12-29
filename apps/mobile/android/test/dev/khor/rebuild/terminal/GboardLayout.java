package dev.khor.rebuild.terminal;

import java.util.ArrayList;
import java.util.Arrays;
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
        final String[] rowReasons = {"missing-label", "missing-label", "missing-label"};
        final int[][] rowGeometry = new int[3][10];
        final List<Key> diagnosticKeys = new ArrayList<>();
        String rejection = "rows-incomplete";
        int layouts;
        String status = "qwerty-incomplete", space = "unknown", letterCase = "unknown";
        Key[] keys;
    }
    private static final class Row {
        final Key[] keys;
        final double step, origin, y, height;
        Row(Key[] keys, double step, double origin, double y, double height) {
            this.keys = keys; this.step = step; this.origin = origin; this.y = y; this.height = height;
        }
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
    private static double median(double[] values) {
        Arrays.sort(values);
        int middle = values.length / 2;
        return values.length % 2 == 0 ? (values[middle - 1] + values[middle]) / 2 : values[middle];
    }
    private static int bounded(double value) {
        return (int)Math.max(-16384, Math.min(16384, Math.round(value)));
    }
    private static List<Row> rows(String letters, List<List<Key>> byToken, Result result, int index) {
        List<Row> found = new ArrayList<>();
        // Seed only a vertical band from an interior key. Horizontal spacing
        // comes from ALL interior adjacent centers, never A/S or an edge width.
        for (Key seed : byToken.get(letters.charAt(1) - 'a')) {
            Key[] row = new Key[letters.length()];
            int matched = 0;
            boolean ambiguous = false;
            for (int i = 0; i < letters.length(); i++) {
                for (Key key : byToken.get(letters.charAt(i) - 'a')) {
                    if (near(key.y(), seed.y(), seed.height() * .2)) {
                        if (row[i] != null) ambiguous = true;
                        row[i] = key;
                    }
                }
                if (row[i] != null) matched++;
            }
            result.matched[index] = Math.max(result.matched[index], matched);
            if (matched != letters.length()) continue;
            if (ambiguous) { result.status = "qwerty-ambiguous"; result.rowReasons[index] = "duplicate-label"; result.rejection = "duplicate-label"; return found; }
            // Retain fixed tokens for diagnostics only after the complete row
            // band is observed. Do not serialize isolated candidate letters.
            for (Key key : row) if (!result.diagnosticKeys.contains(key)) result.diagnosticKeys.add(key);
            double[] gaps = new double[row.length - 3];
            double[] heights = new double[row.length - 2], centers = new double[row.length - 2];
            for (int i = 1; i < row.length - 1; i++) {
                heights[i - 1] = row[i].height();
                centers[i - 1] = row[i].y();
                if (i > 1) gaps[i - 2] = row[i].x() - row[i - 1].x();
            }
            double step = median(gaps), height = median(heights), y = median(centers);
            double[] origins = new double[row.length - 2];
            for (int i = 1; i < row.length - 1; i++) origins[i - 1] = row[i].x() - i * step;
            double origin = median(origins);
            int left = row[0].left, top = row[0].top, right = row[row.length - 1].right, bottom = row[0].bottom;
            for (Key key : row) { top = Math.min(top, key.top); bottom = Math.max(bottom, key.bottom); }
            result.rowGeometry[index] = new int[]{bounded(origin), bounded(y), bounded(step), bounded(height),
                    left, top, right, bottom, bounded(row[0].width()), bounded(row[row.length - 1].width())};
            String reason = "none";
            if (step <= 0 || height <= 0 || step < height * .45 || step > height * 2) reason = "inner-spacing";
            for (int i = 0; i < row.length && reason.equals("none"); i++) {
                Key key = row[i];
                if (!near(key.y(), y, height * .2) || !near(key.height(), height, height * .25)) reason = "row-height";
                else if (i > 0 && i < row.length - 1) {
                    if (!near(key.x(), origin + i * step, step * .16)) reason = "inner-spacing";
                    else if (key.width() < step * .5 || key.width() > step * 1.2) reason = "inner-width";
                } else {
                    // IMEs may expand edge hit regions outward to the screen
                    // edge. Their inner boundary and ideal center still have
                    // to agree with the observed interior grid.
                    double ideal = origin + i * step;
                    if (key.width() < step * .5 || key.width() > step * 2 ||
                            ideal < key.left || ideal > key.right ||
                            (i == 0 && !near(key.right, ideal + step * .5, step * .25)) ||
                            (i != 0 && !near(key.left, ideal - step * .5, step * .25))) reason = "edge-inner-boundary";
                }
                if (i > 0 && row[i - 1].overlaps(key)) reason = "overlap";
            }
            result.rowReasons[index] = reason;
            if (reason.equals("none")) found.add(new Row(row, step, origin, y, height));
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
        if (observations.size() > 128) { result.status = "qwerty-ambiguous"; result.rejection = "token-limit"; return result; }
        for (Key key : observations) {
            if (key.token < 0 || key.token >= 28 || key.left < 0 || key.top < 0 ||
                    key.right > 16384 || key.bottom > 16384 || key.width() <= 0 || key.height() <= 0) {
                result.status = "qwerty-invalid-bounds"; result.rejection = "invalid-bounds"; return result;
            }
            tokens.get(key.token).add(key);
            if (tokens.get(key.token).size() > 8) { result.status = "qwerty-ambiguous"; result.rejection = "token-limit"; return result; }
        }
        List<List<Row>> rows = new ArrayList<>();
        for (int i = 0; i < 3; i++) {
            rows.add(rows(ROWS[i], tokens, result, i));
            if (result.status.equals("qwerty-ambiguous")) return result;
        }
        for (int count : result.rows) if (count > 1) { result.status = "qwerty-ambiguous"; result.rejection = "multiple-rows"; return result; }
        List<Key> spaces = new ArrayList<>(tokens.get(26));
        spaces.addAll(tokens.get(27));
        for (Key space : spaces) {
            int[] base = result.rowGeometry[2];
            if (base[2] > 0 && space.y() > base[1] && space.width() >= base[2] * 2.5)
                result.diagnosticKeys.add(space);
        }
        for (Row top : rows.get(0)) for (Row middle : rows.get(1)) for (Row base : rows.get(2)) {
            double step = top.step, height = top.height;
            if (!near(middle.step, step, step * .15) || !near(base.step, step, step * .15)) {
                result.rejection = "cross-row-step"; continue;
            }
            if (!near(middle.origin - top.origin, step * .5, step * .3) ||
                    !near(base.origin - middle.origin, step, step * .35)) {
                result.rejection = "cross-row-indent"; continue;
            }
            double firstGap = middle.y - top.y, secondGap = base.y - middle.y;
            if (firstGap < height * .65 || firstGap > height * 1.8 ||
                    !near(firstGap, secondGap, height * .25) ||
                    !near(middle.height, height, height * .25) || !near(base.height, height, height * .25)) {
                result.rejection = "cross-row-gap"; continue;
            }
            result.rejection = "space-shape";
            for (Key space : spaces) {
                double gap = space.y() - base.y;
                if (!near(gap, firstGap, height * .35) || space.width() < step * 2.5 ||
                        space.width() > step * 8 || !near(space.height(), height, height * .35) ||
                        !near(space.x(), top.origin + 4.5 * step, step * 1.5)) continue;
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
                if (overlap) { result.status = "qwerty-ambiguous"; result.rejection = "overlap"; return result; }
                result.layouts++;
                result.keys = complete;
                result.space = space.token == 26 ? "space-token" : "english-us-token";
                result.letterCase = upper ? lower ? "mixed" : "upper" : "lower";
            }
        }
        if (result.layouts > 1) { result.status = "qwerty-ambiguous"; result.rejection = "multiple-layouts"; }
        else if (result.layouts == 1) {
            result.status = result.letterCase.equals("lower") ? "qwerty-ready" : "qwerty-case-unsupported";
            result.rejection = result.letterCase.equals("lower") ? "none" : "letter-case";
        }
        return result;
    }
}
