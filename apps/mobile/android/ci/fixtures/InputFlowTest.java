package dev.khor.rebuild.terminal;

import java.nio.charset.StandardCharsets;
import java.util.Arrays;

/** Exercises the same queue and dispatch turn used by ShellScreen, without Android. */
public final class InputFlowTest {
    private static void require(boolean value, String message) {
        if (!value) throw new AssertionError(message);
    }
    private static byte[] text(String value) { return value.getBytes(StandardCharsets.UTF_8); }
    private static void merge() {
        InputFlow flow = new InputFlow(); Object owner = new Object();
        flow.offer(owner, 1, text("a")); flow.offer(owner, 1, text("界")); flow.offer(owner, 1, text("b"));
        require(flow.size() == 3, "capacity must count original events before dispatch");
        require(Arrays.equals(flow.poll(owner, 1), text("a界b")), "adjacent queued text was not coalesced");
        require(flow.isEmpty(), "coalesced events not consumed");
    }
    private static void fairness() throws Exception {
        InputFlow flow = new InputFlow(); Object owner = new Object();
        int[] inputs = {0}, reads = {0};
        flow.offer(owner, 1, text("x"));
        flow.writeTurn(owner, 1, () -> true, bytes -> {
            inputs[0]++;
            require(inputs[0] <= 8, "continuous input starved the real read turn");
            require(flow.offer(owner, 1, text("x")), "replacement input rejected");
        });
        reads[0]++; // ShellScreen performs its existing client.read after writeTurn returns.
        require(inputs[0] == 8 && reads[0] == 1 && flow.size() == 1, "read quantum mismatch");
        InputFlow single = new InputFlow(); single.offer(owner, 1, text("x"));
        inputs[0] = 0; reads[0] = 0;
        single.writeTurn(owner, 1, () -> true, bytes -> inputs[0]++);
        reads[0]++;
        require(inputs[0] == 1 && reads[0] == 1, "ordinary first input gained extra calls");
    }
    private static void boundaries() {
        for (String control : new String[]{"\n", "\r", "\t", "\033[A", "\u0085", "\u200D", "\u2028", "\u2029"}) {
            InputFlow flow = new InputFlow(); Object owner = new Object();
            flow.offer(owner, 1, text("a")); flow.offer(owner, 1, text(control)); flow.offer(owner, 1, text("b"));
            require(Arrays.equals(flow.poll(owner, 1), text("a")), "merged into control boundary");
            require(Arrays.equals(flow.poll(owner, 1), text(control)), "control boundary changed");
            require(Arrays.equals(flow.poll(owner, 1), text("b")), "merged across control boundary");
        }
        InputFlow flow = new InputFlow(); Object owner = new Object();
        flow.offer(owner, 1, text("a")); flow.boundary(); flow.offer(owner, 1, text("b"));
        require(Arrays.equals(flow.poll(owner, 1), text("a")), "merged across resize/response boundary");
        require(Arrays.equals(flow.poll(owner, 1), text("b")), "boundary lost input");
        flow.offer(owner, 1, new byte[]{(byte)0xC0, (byte)0xAF}); flow.offer(owner, 1, text("x"));
        require(flow.poll(owner, 1).length == 2 && flow.poll(owner, 1).length == 1, "malformed UTF-8 merged");
        char[] wide = new char[200]; Arrays.fill(wide, '界');
        flow.offer(owner, 1, text(new String(wide))); flow.offer(owner, 1, text(new String(wide)));
        require(flow.poll(owner, 1).length == 600 && flow.poll(owner, 1).length == 600, "UTF-8 byte bound used character count");
        byte[] full = new byte[1024]; Arrays.fill(full, (byte)'a');
        flow.offer(owner, 1, full); flow.offer(owner, 1, text("b"));
        require(flow.poll(owner, 1).length == 1024 && flow.poll(owner, 1).length == 1, "packet size exceeded");
    }
    private static void capacity() {
        InputFlow flow = new InputFlow(); Object owner = new Object();
        for (int i = 0; i < 16; i++) require(flow.offer(owner, 1, text("x")), "event rejected below 16");
        require(!flow.offer(owner, 1, text("x")), "coalescing expanded event capacity");
        require(flow.size() == 16, "event capacity changed");
        flow.poll(owner, 1);
        require(flow.isEmpty(), "queued compatible burst was not reduced");
    }
    private static void frozenAndUnknown() throws Exception {
        InputFlow flow = new InputFlow(); Object owner = new Object();
        byte[] caller = text("first"); flow.offer(owner, 1, caller); caller[0] = 'X';
        byte[] frozen = flow.poll(owner, 1);
        flow.offer(owner, 1, text("a")); flow.offer(owner, 1, text("b"));
        require(Arrays.equals(frozen, text("first")), "inflight payload changed");
        final int[] dispatched = {0};
        final byte[][] unknown = {null};
        try {
            flow.writeTurn(owner, 1, () -> true, bytes -> {
                dispatched[0]++; unknown[0] = bytes;
                flow.offer(owner, 1, text("later"));
                throw new Exception("synthetic unknown");
            });
            throw new AssertionError("unknown input was silently continued");
        } catch (Exception expected) { require(dispatched[0] == 1, "unknown input replayed"); }
        flow.clear();
        require(flow.isEmpty() && Arrays.equals(frozen, text("first")), "withdrawal changed inflight bytes");
        require(Arrays.equals(unknown[0], text("ab")), "enqueue or withdrawal changed unknown payload");
    }
    private static void generations() throws Exception {
        InputFlow flow = new InputFlow(); Object a = new Object(), b = new Object();
        flow.offer(a, 1, text("a")); flow.offer(b, 1, text("b"));
        require(Arrays.equals(flow.poll(a, 1), text("a")), "cross-binding merge");
        require(flow.poll(a, 1) == null && flow.size() == 1, "old binding consumed replacement");
        require(Arrays.equals(flow.poll(b, 1), text("b")), "replacement lost");
        flow.offer(a, 1, text("a")); flow.offer(a, 2, text("b"));
        require(Arrays.equals(flow.poll(a, 1), text("a")), "same binding crossed generation boundary");
        require(Arrays.equals(flow.poll(a, 2), text("b")), "new generation lost");
        flow.offer(a, 1, text("old")); flow.clear(); flow.offer(a, 2, text("new"));
        require(flow.poll(a, 1) == null && flow.size() == 1, "old generation consumed new input");
        require(Arrays.equals(flow.poll(a, 2), text("new")), "reconnect lost new input");
        boolean[] live = {true}; int[] sent = {0};
        flow.offer(a, 2, text("a")); flow.boundary(); flow.offer(a, 2, text("b"));
        flow.writeTurn(a, 2, () -> live[0], bytes -> { sent[0]++; live[0] = false; flow.clear(); });
        require(sent[0] == 1 && flow.isEmpty(), "withdrawal dispatched another input");
    }
    public static void main(String[] args) throws Exception {
        String selected = args.length == 0 ? "all" : args[0];
        if (selected.equals("all") || selected.equals("merge")) merge();
        if (selected.equals("all") || selected.equals("fairness")) fairness();
        if (selected.equals("all") || selected.equals("boundaries")) boundaries();
        if (selected.equals("all") || selected.equals("capacity")) capacity();
        if (selected.equals("all") || selected.equals("frozen")) frozenAndUnknown();
        if (selected.equals("all") || selected.equals("generations")) generations();
        require(Arrays.asList("all","merge","fairness","boundaries","capacity","frozen","generations").contains(selected), "unknown control");
        System.out.println("input flow controls passed: " + selected);
    }
}
