package dev.khor.rebuild.terminal;

import android.content.Context;
import android.content.res.Configuration;
import android.graphics.Bitmap;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.Canvas;
import java.util.HashMap;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.text.InputType;
import android.util.TypedValue;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;

/** Main-thread native view. The authenticated client owns the PTY and grants. */
final class TerminalView extends View {
    interface InputSink {
        // Only enqueue on the selected, already authenticated route. Never block or retry here.
        boolean enqueue(Binding binding, byte[] bytes);
        // Ordering fence only; never translate resize or a device reply into input.
        default void boundary(Binding binding) {}
    }

    static final class Binding {
        private final long authority;
        private Binding(long authority) { this.authority = authority; }
    }

    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint bitmapPaint = new Paint(Paint.FILTER_BITMAP_FLAG);
    private final ArrayList<Sprite> sprites = new ArrayList<>();
    private HashMap<Long, Bitmap> textures = new HashMap<>();
    private final ArrayList<Cell> cells = new ArrayList<>();
    private final boolean dark;
    private final int paper, accent;
    private final float advance, line, baseline;
    private int columns = 80, rows = 24;
    private long handle;
    private Binding binding;
    private InputSink sink;
    private boolean active, ready, write, held;
    private TerminalInput editor;
    private TerminalInput.Generation inputGeneration = new TerminalInput.Generation();
    private float anchorY, anchorX;
    private Binding tapOwner;
    private long frameGeneration;
    private boolean dragged;

    TerminalView(Context context) {
        super(context);
        setFocusableInTouchMode(true);
        setContentDescription("终端");
        if (android.os.Build.VERSION.SDK_INT >= 26)
            setImportantForAutofill(IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS);
        if (android.os.Build.VERSION.SDK_INT >= 30)
            setImportantForContentCapture(IMPORTANT_FOR_CONTENT_CAPTURE_NO_EXCLUDE_DESCENDANTS);
        dark = (getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK)
                == Configuration.UI_MODE_NIGHT_YES;
        int[] theme = Ghostty.theme(dark);
        paper = Integer.rotateRight(theme[0], 8);
        accent = Integer.rotateRight(theme[2], 8);
        setBackgroundColor(paper);
        paint.setTypeface(Typeface.MONOSPACE);
        paint.setTextSize(TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, theme[4],
                getResources().getDisplayMetrics()));
        advance = paint.measureText("M");
        line = (float)Math.ceil(paint.getFontSpacing());
        baseline = -paint.ascent();
        handle = Ghostty.create(columns, rows);
        if (handle == 0) throw new IllegalStateException("terminal unavailable");
    }

    /** Call only after the host confirms this session. Replacement retires all old callbacks. */
    Binding attach(long authority, boolean control, InputSink output) {
        if (!active || authority <= 0 || output == null) return null;
        revoke(binding);
        if (Ghostty.attach(handle, authority) != 0) return null;
        binding = new Binding(authority);
        sink = output;
        return authorize(control);
    }

    private Binding authorize(boolean control) {
        if (Ghostty.access(handle, binding.authority, control) != 0) {
            revoke(binding);
            return null;
        }
        ready = true;
        write = control;
        if (!updateSize() || !snapshot()) return null;
        resetEditor(14); // authorization established
        return binding;
    }

    void revoke(Binding expected) {
        if (expected == null || expected != binding) return;
        binding = null;
        sink = null;
        clear();
        Ghostty.detach(handle, expected.authority);
    }

    /** Freeze the last authorized frame in the foreground only. No stale
     * input connection or editor can send through a suspended transport. */
    boolean hold(Binding current) {
        if (!active || !ready || binding == null || binding != current) return false;
        held = true;
        write = false;
        resetEditor(15); // explicitly held
        return Ghostty.access(handle, current.authority, false) == 0;
    }

    Binding lifecycle(boolean foreground) {
        if (active == foreground || handle == 0) return null;
        active = foreground;
        clear();
        if (Ghostty.lifecycle(handle, active) != 0) revoke(binding);
        // A verification issued before suspension must not restore this view.
        if (!active && binding != null) binding = new Binding(binding.authority);
        return binding;
    }

    /** A foreground transition alone cannot restore even read access. */
    Binding resume(Binding previous, boolean control) {
        if (!active || ready || previous == null || previous != binding) return null;
        if (Ghostty.resume(handle, previous.authority) != 0) return null;
        binding = new Binding(previous.authority);
        return authorize(control);
    }

    void close() {
        revoke(binding);
        active = false;
        if (handle != 0) Ghostty.destroy(handle);
        handle = 0;
    }

    private void clear() {
        ready = write = held = false;
        cells.clear();
        sprites.clear();
        textures.clear();
        dragged = false;
        resetEditor(16); // clear/lifecycle/revocation boundary
        invalidate();
    }

    private void resetEditor(int observation) {
        tapOwner = null;
        observeInput(observation); // Optional counter only, before any boundary mutation.
        TerminalInput.Generation previous = inputGeneration;
        inputGeneration = new TerminalInput.Generation();
        previous.retire();
        editor = null;
        if (isAttachedToWindow()) getContext().getSystemService(InputMethodManager.class).restartInput(this);
    }

    boolean receive(Binding current, byte[] bytes) {
        if (!ready || held || current != binding) return false;
        // There is no device-reply output channel in this adapter. Conservatively
        // fence every remote feed so generated replies cannot bridge queued text.
        if (bytes != null && bytes.length > 0 && sink != null) sink.boundary(binding);
        if (Ghostty.feed(handle, binding.authority, bytes) != 0) {
            revoke(current);
            return false;
        }
        return snapshot();
    }

    // Optional synthetic-test observer. No text, key code or return value crosses it.
    java.util.function.IntConsumer inputObserver;

    void observeInput(int kind) {
        if (inputObserver != null) inputObserver.accept(kind);
    }

    boolean acceptsInput(TerminalInput caller) {
        return active && ready && write && !held && binding != null && caller != null
                && caller.current(inputGeneration);
    }

    boolean submit(TerminalInput caller, String value) {
        if (!acceptsInput(caller) || value.length() > 1024) {
            observeInput(6); return false;
        }
        if (value.isEmpty()) { observeInput(7); return true; }
        byte[] bytes = value.getBytes(StandardCharsets.UTF_8);
        if (bytes.length > 1024) return false;
        return send(bytes);
    }

    private boolean send(byte[] bytes) {
        byte[] accepted = Ghostty.input(handle, binding.authority, bytes);
        if (accepted == null) observeInput(8);
        else if (sink.enqueue(binding, accepted)) { observeInput(10); return true; }
        else observeInput(9);
        // A full or uncertain sink cannot inherit further writes or replay input.
        write = false;
        Ghostty.access(handle, binding.authority, false);
        resetEditor(17); // failed/uncertain output sink
        return false;
    }

    @Override public boolean onCheckIsTextEditor() { return write; }

    @Override public InputConnection onCreateInputConnection(EditorInfo info) {
        if (!active || !ready || !write || held || binding == null) return null;
        info.initialSelStart = info.initialSelEnd = 0;
        info.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        info.imeOptions = EditorInfo.IME_ACTION_NONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI
                | EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;
        // IMM may query a candidate and then abandon it. Only an explicit
        // scope boundary retires the keyboard's still-served connection.
        editor = new TerminalInput(this, inputGeneration);
        return editor;
    }

    @Override public boolean onKeyDown(int code, KeyEvent event) {
        if (!write) return super.onKeyDown(code, event);
        if (editor == null || !editor.current(inputGeneration)) editor = new TerminalInput(this, inputGeneration);
        return editor.key(event) || super.onKeyDown(code, event);
    }

    @Override protected void onSizeChanged(int width, int height, int oldWidth, int oldHeight) {
        if (ready && updateSize()) snapshot();
    }

    private boolean updateSize() {
        if (getWidth() == 0 || getHeight() == 0) return true;
        int cols = Math.max(2, Math.min(512, (int)(getWidth() / advance)));
        int lines = Math.max(1, Math.min(256, (int)(getHeight() / line)));
        if (Ghostty.metrics(handle, binding.authority, Math.min(127, Math.max(1, Math.round(advance))),
                Math.min(255, Math.max(1, Math.round(line)))) != 0) {
            revoke(binding);
            return false;
        }
        if (columns == cols && rows == lines) return true;
        if (sink != null) sink.boundary(binding);
        if (Ghostty.resize(handle, binding.authority, cols, lines) != 0) {
            revoke(binding);
            return false;
        }
        columns = cols;
        rows = lines;
        return true;
    }

    private static final class Cell {
        final int x, y, width, color, background;
        final boolean bold, cursor;
        final String text;
        Cell(ByteBuffer bytes) {
            y = bytes.getShort() & 0xffff;
            x = bytes.getShort() & 0xffff;
            width = bytes.get() & 0xff;
            int style = bytes.get();
            bold = (style & 1) != 0;
            cursor = (style & 2) != 0;
            color = Integer.rotateRight(bytes.getInt(), 8);
            background = Integer.rotateRight(bytes.getInt(), 8);
            int size = bytes.getShort() & 0xffff;
            if (size > bytes.remaining()) throw new IllegalArgumentException("truncated cell");
            text = new String(bytes.array(), bytes.position(), size, StandardCharsets.UTF_8);
            bytes.position(bytes.position() + size);
        }
    }

    private static final class Sprite {
        final Bitmap bitmap;
        final Rect source;
        final RectF target;
        final int plane;
        Sprite(Bitmap bitmap, long[] info, RectF target) {
            this.bitmap = bitmap;
            this.target = target;
            plane = (int)info[1];
            source = new Rect((int)info[4], (int)info[5], (int)(info[4]+info[6]), (int)(info[5]+info[7]));
        }
    }

    private void readImages(long generation, long count) {
        if (count < 0 || count > 512) throw new IllegalArgumentException("invalid image count");
        sprites.clear();
        if (count == 0) { textures.clear(); return; }
        HashMap<Long, Bitmap> visible = new HashMap<>();
        for (int i = 0; i < count; i++) {
            float[] rect = new float[4];
            long[] info = Ghostty.image(handle, binding.authority, generation, i, rect);
            if (info == null) throw new IllegalArgumentException("stale image placement");
            Bitmap bitmap = visible.get(info[0]);
            if (bitmap == null) bitmap = textures.get(info[0]);
            if (bitmap == null) {
                int[] pixels = Ghostty.pixels(handle, binding.authority, generation, i);
                if (pixels == null) throw new IllegalArgumentException("stale image pixels");
                bitmap = Bitmap.createBitmap(pixels, (int)info[2], (int)info[3], Bitmap.Config.ARGB_8888);
            }
            visible.put(info[0], bitmap);
            sprites.add(new Sprite(bitmap, info, new RectF(rect[0]*advance, rect[1]*line,
                    (rect[0]+rect[2])*advance, (rect[1]+rect[3])*line)));
        }
        textures = visible;
    }

    private void drawImages(Canvas canvas, int plane) {
        for (Sprite image : sprites) if (image.plane == plane)
            canvas.drawBitmap(image.bitmap, image.source, image.target, bitmapPaint);
    }

    private boolean snapshot() {
        long[] capture = new long[2];
        byte[] frame = Ghostty.frame(handle, binding.authority, dark, capture);
        cells.clear();
        try {
            if (frame == null) throw new IllegalArgumentException("stale frame");
            frameGeneration = capture[0];
            readImages(capture[0], capture[1]);
            ByteBuffer data = ByteBuffer.wrap(frame).order(ByteOrder.LITTLE_ENDIAN);
            while (data.hasRemaining()) {
                if (data.remaining() < 16) throw new IllegalArgumentException("truncated frame");
                Cell cell = new Cell(data);
                if (cell.width < 1 || cell.width > 2 || cell.y >= rows || cell.x >= columns)
                    throw new IllegalArgumentException("invalid geometry");
                cells.add(cell);
            }
        } catch (IllegalArgumentException e) {
            revoke(binding);
            return false;
        }
        invalidate();
        return true;
    }

    @Override protected void onDraw(Canvas canvas) {
        if (!ready) return;
        drawImages(canvas, 0);
        for (Cell cell : cells) {
            float left = cell.x * advance, top = cell.y * line;
            if (cell.background != paper || cell.cursor) {
                paint.setColor(cell.cursor ? accent : cell.background);
                canvas.drawRect(left, top, left + cell.width * advance, top + line, paint);
            }
        }
        drawImages(canvas, 1);
        for (Cell cell : cells) {
            float left = cell.x * advance, top = cell.y * line;
            paint.setColor(cell.cursor ? paper : cell.color);
            paint.setFakeBoldText(cell.bold);
            canvas.drawText(cell.text, left, top + baseline, paint);
        }
        drawImages(canvas, 2);
    }

    @Override public boolean performClick() {
        super.performClick();
        if (!write) return false;
        requestFocus();
        getContext().getSystemService(InputMethodManager.class).showSoftInput(this, 0);
        return true;
    }

    boolean scrollViewport(Binding expected, int lines) {
        return ready && !held && expected != null && expected == binding
                && Ghostty.scroll(handle, expected.authority, lines) == 0 && snapshot();
    }

    @Override public boolean onTouchEvent(MotionEvent event) {
        if (!ready || held) return false;
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                tapOwner = write ? binding : null;
                anchorX = event.getX();
                anchorY = event.getY();
                dragged = false;
                return true;
            case MotionEvent.ACTION_MOVE:
                int lines = (int)((anchorY - event.getY()) / line);
                if (lines != 0) {
                    dragged = true;
                    anchorY -= lines * line;
                    scrollViewport(binding, lines);
                }
                return true;
            case MotionEvent.ACTION_UP:
                Binding owner = tapOwner;
                tapOwner = null;
                if (!dragged && owner != null && owner == binding && active && write) {
                    float x = event.getX(), y = event.getY();
                    if (x < 0 || y < 0 || (int)(x / advance) != (int)(anchorX / advance)
                            || (int)(y / line) != (int)(anchorY / line)) return true;
                    byte[] click = Ghostty.click(handle, owner.authority, frameGeneration,
                            (int)(x / advance), (int)(y / line));
                    if (click != null) send(click);
                    else performClick();
                }
                return true;
            case MotionEvent.ACTION_CANCEL:
            case MotionEvent.ACTION_POINTER_DOWN:
                tapOwner = null;
                return true;
            default:
                return false;
        }
    }
}
