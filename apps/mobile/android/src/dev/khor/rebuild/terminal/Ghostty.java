package dev.khor.rebuild.terminal;

/** A bounded, copying boundary. The Rust handle is an opaque id, never a pointer. */
final class Ghostty {
    static { System.loadLibrary("khor_terminal"); }
    private Ghostty() {}

    static native long create(int columns, int rows);
    static native void destroy(long handle);
    static native int attach(long handle, long authority);
    static native int detach(long handle, long authority);
    static native int lifecycle(long handle, boolean foreground);
    static native int resume(long handle, long authority);
    static native int access(long handle, long authority, boolean control);
    static native int feed(long handle, long authority, byte[] bytes);
    static native byte[] input(long handle, long authority, byte[] bytes);
    static native byte[] frame(long handle, long authority, boolean dark, long[] capture);
    static native byte[] click(long handle, long authority, long generation, int column, int row);
    static native int metrics(long handle, long authority, int width, int height);
    static native long[] image(long handle, long authority, long generation, int index, float[] dest);
    static native int[] pixels(long handle, long authority, long generation, int index);
    static native int[] theme(boolean dark);
    static native int scroll(long handle, long authority, int lines);
    static native int resize(long handle, long authority, int columns, int rows);
}
