package dev.khor.rebuild.terminal;

import java.util.ArrayDeque;
import java.util.Arrays;
import java.nio.ByteBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.CodingErrorAction;
import java.nio.charset.StandardCharsets;

/** Pending UI events only. Removing a packet freezes it for one transport call. */
final class InputFlow {
    static final int CAPACITY = 16, MAX_BYTES = 1024, WRITES_PER_TURN = 8;
    interface Live { boolean current(); }
    interface Writer { void send(byte[] bytes) throws Exception; }
    private static final class Event {
        final Object binding;
        final long generation, segment;
        final byte[] bytes;
        final boolean text;
        Event(Object binding, long generation, long segment, byte[] bytes) {
            this.binding = binding;
            this.generation = generation;
            this.segment = segment;
            this.bytes = Arrays.copyOf(bytes, bytes.length);
            this.text = plainText(this.bytes);
        }
    }
    private static boolean plainText(byte[] bytes) {
        boolean ascii = true;
        for (byte value : bytes) {
            int scalar = value & 255;
            if (scalar < 32 || scalar == 127) return false;
            if (scalar >= 128) ascii = false;
        }
        if (ascii) return true;
        try {
            String text = StandardCharsets.UTF_8.newDecoder()
                    .onMalformedInput(CodingErrorAction.REPORT)
                    .onUnmappableCharacter(CodingErrorAction.REPORT)
                    .decode(ByteBuffer.wrap(bytes)).toString();
            for (int i = 0; i < text.length();) {
                int scalar = text.codePointAt(i);
                i += Character.charCount(scalar);
                int kind = Character.getType(scalar);
                if (kind == Character.CONTROL || kind == Character.FORMAT
                        || kind == Character.LINE_SEPARATOR || kind == Character.PARAGRAPH_SEPARATOR) return false;
            }
            return true;
        } catch (CharacterCodingException invalid) { return false; }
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
        int count = 0, length = 0;
        for (Event event : events) {
            if (count > 0 && (!first.text || !event.text || event.binding != binding
                    || event.generation != generation || event.segment != first.segment
                    || length + event.bytes.length > MAX_BYTES)) break;
            count++;
            length += event.bytes.length;
        }
        if (count == 1) return events.removeFirst().bytes;
        byte[] packet = new byte[length];
        int offset = 0;
        for (int i = 0; i < count; i++) {
            byte[] bytes = events.removeFirst().bytes;
            System.arraycopy(bytes, 0, packet, offset, bytes.length);
            offset += bytes.length;
        }
        return packet;
    }
    synchronized int size() { return events.size(); }
    synchronized boolean isEmpty() { return events.isEmpty(); }
    synchronized void clear() { events.clear(); segment++; }
    int writeTurn(Object binding, long generation, Live live, Writer writer) throws Exception {
        int sent = 0;
        byte[] next;
        while (sent < WRITES_PER_TURN && live.current() && (next = poll(binding, generation)) != null) {
            if (!live.current()) break;
            writer.send(next);
            sent++;
        }
        return sent;
    }
}
