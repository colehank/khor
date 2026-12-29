package dev.khor.rebuild.terminal;

/** Callback projection only: no Android, network switch or recovery is simulated. */
public final class NetworkChangeGateTest {
    private static void need(boolean value) { if (!value) throw new AssertionError("network callback fence violated"); }
    public static void main(String[] args) {
        NetworkChangeGate gate = new NetworkChangeGate();
        long absent = gate.ticket();
        need(!gate.accepts(absent));
        gate.enter("wifi-1");
        long first = gate.ticket();
        need(gate.accepts(first) && !gate.accepts(absent));
        int accepted = 0;
        for (int i = 0; i < 1000; i++) if (gate.links(first, "wifi-1", "v4+v6/routes")) accepted++;
        need(accepted == 1);
        need(gate.links(first, "wifi-1", "v4-only-new-route"));
        need(gate.links(first, "wifi-1", "v6-only-new-route"));
        need(!gate.links(first, "other", "v6-only-new-route"));
        need(gate.transports(first, "wifi-1", 1));
        for (int i = 0; i < 1000; i++) need(!gate.transports(first, "wifi-1", 1));
        need(gate.transports(first, "wifi-1", 2)); // Actual transport projection changed.
        need(gate.available(first, "wifi-2"));
        // First LP/caps can precede the main-thread availability Runnable.
        need(gate.links(first, "wifi-2", "first-metadata"));
        need(gate.transports(first, "wifi-2", 1));
        need(!gate.available(first, "wifi-2"));
        need(!gate.lost(first, "wifi-1"));
        need(gate.isPath(first, "wifi-2"));
        need(gate.available(first, "wifi-3"));
        need(!gate.isPath(first, "wifi-2")); // Queued old availability/hints are retired.
        need(!gate.lost(first, "wifi-2"));
        need(gate.available(first, "wifi-2"));
        need(!gate.links(first, "wifi-1", "late"));
        need(gate.links(first, "wifi-2", "same-type-new-network"));
        final long oldRegistration = first;
        Runnable lateRegistration = () -> {
            need(!gate.available(oldRegistration, "stale-network"));
            need(!gate.links(oldRegistration, "wifi-2", "late-after-resume"));
            need(!gate.lost(oldRegistration, "wifi-2"));
        };
        gate.leave();
        need(!gate.accepts(first) && !gate.links(first, "wifi-2", "background"));
        gate.enter("wifi-2");
        long second = gate.ticket();
        lateRegistration.run();
        need(second != first && !gate.accepts(first));
        need(!gate.transports(first, "wifi-2", 4));
        need(gate.transports(second, "wifi-2", 4)); // VPN/underlay projection.
        long before = gate.revision(second);
        need(gate.register(second, () -> {
            need(gate.available(second, "between-query-and-registration"));
            need(gate.links(second, "between-query-and-registration", "first-LP"));
        }, () -> { throw new AssertionError("successful registration rolled back"); }));
        need(gate.reconcile(second, before, "stale-query-result").equals("between-query-and-registration"));
        need(!gate.links(second, "between-query-and-registration", "first-LP"));
        need(!gate.lost(second, "wifi-2"));
        need(!gate.available(second, "between-query-and-registration"));
        need(!gate.links(second, "between-query-and-registration", "first-LP"));
        gate.leave();
        gate.enter("query-A");
        long third = gate.ticket(), sampled = gate.revision(third);
        need(gate.register(third, () -> {}, () -> { throw new AssertionError("unexpected rollback"); }));
        need(gate.reconcile(third, sampled, "query-B").equals("query-B"));
        need(!gate.available(third, "query-B"));
        need(gate.links(third, "query-B", "first-B-LP"));
        boolean[] owned = {false};
        need(!gate.register(third, () -> {
            owned[0] = true; // A platform may allocate before throwing.
            throw new IllegalStateException("synthetic-registration-failure");
        }, () -> owned[0] = false));
        need(!owned[0] && !gate.accepts(third));
        need(!gate.links(third, "query-B", "late-partial-registration"));
        gate.leave();
        need(!gate.accepts(second));
        System.out.println("network change gate: duplicate, same-network family/route, transport and foreground-window controls passed; no device exercised");
    }
}
