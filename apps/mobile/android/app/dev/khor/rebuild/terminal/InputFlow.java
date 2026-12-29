package dev.khor.rebuild.terminal;

import java.util.ArrayDeque;
import java.util.Arrays;

/** Pending UI events only. Removing a packet freezes it for one transport call. */
final class InputFlow {
    static final int CAPACITY = 16, MAX_BYTES = 1024, WRITES_PER_TURN = 8;
    interface Live { boolean current(); }
    interface Writer { void send(byte[] bytes) throws Exception; }
    private static final class Event {
        final Object binding;
        final long generation, segment;
        final byte[] bytes;
        Event(Object binding, long generation, long segment, byte[] bytes) {
            this.binding = binding;
            this.generation = generation;
            this.segment = segment;
            this.bytes = Arrays.copyOf(bytes, bytes.length);
        }
    }
    private final ArrayDeque<Event> events = new ArrayDeque<>();
    private long segment;
    synchronized boolean offer(Object binding, long generation, byte[] bytes) {
        if (binding == null || bytes == null || bytes.length == 0 || bytes.length > MAX_BYTES
                || events.size() == CAPACITY) return false;
        events.addLast(new Event(binding, generation, segment, bytes));
        return true;
    }
    synchronized void boundary() { segment++; }
    synchronized byte[] poll(Object binding, long generation) {
        Event first = events.peekFirst();
        if (first == null || first.binding != binding || first.generation != generation) return null;
        return events.removeFirst().bytes;
    }
    synchronized int size() { return events.size(); }
    synchronized boolean isEmpty() { return events.isEmpty(); }
    synchronized void clear() { events.clear(); segment++; }
    int writeTurn(Object binding, long generation, Live live, Writer writer) throws Exception {
        int sent = 0;
        byte[] next;
        while (live.current() && (next = poll(binding, generation)) != null) {
            if (!live.current()) break;
            writer.send(next);
            sent++;
        }
        return sent;
    }
}
