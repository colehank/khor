package dev.khor.rebuild.terminal;

import java.util.Objects;

/** Foreground OS callbacks only. Keeps one snapshot; never queues or logs it. */
final class NetworkChangeGate {
    private volatile long window;
    private long revision;
    private boolean active, knownTransports;
    private Object path, links;
    private int transports;

    long ticket() { return window; }
    synchronized boolean accepts(long ticket) { return active && ticket == window; }
    synchronized void enter(Object current) {
        window++;
        active = true;
        revision = 0;
        reset(current);
    }
    synchronized void leave() {
        window++;
        active = false;
        reset(null);
    }
    private void reset(Object next) {
        path = next;
        links = null;
        knownTransports = false;
    }
    synchronized boolean isPath(long ticket, Object current) {
        return accepts(ticket) && Objects.equals(path, current);
    }
    synchronized boolean available(long ticket, Object next) {
        if (!accepts(ticket) || Objects.equals(path, next)) return false;
        reset(next); // Before main-thread dispatch: first metadata belongs here.
        revision++;
        return true;
    }
    synchronized boolean lost(long ticket, Object previous) {
        if (!isPath(ticket, previous)) return false;
        reset(null);
        revision++;
        return true;
    }
    synchronized long revision(long ticket) { return accepts(ticket) ? revision : -1; }
    synchronized Object reconcile(long ticket, long beforeRegistration, Object actual) {
        if (!accepts(ticket)) return null;
        // A callback that raced the query is newer than that snapshot. Preserve
        // its identity and first LP/capabilities instead of overwriting them.
        if (revision == beforeRegistration && !Objects.equals(path, actual)) {
            reset(actual);
            revision++;
        }
        return path;
    }
    boolean register(long ticket, Runnable start, Runnable rollback) {
        if (!accepts(ticket)) return false;
        try {
            start.run();
            if (accepts(ticket)) return true;
        } catch (RuntimeException unavailable) { /* Fail closed and release partial registration. */ }
        if (accepts(ticket)) leave();
        try { rollback.run(); } catch (RuntimeException unavailable) { /* Window is already retired. */ }
        return false;
    }
    synchronized boolean links(long ticket, Object current, Object snapshot) {
        if (!accepts(ticket) || !Objects.equals(path, current) || Objects.equals(links, snapshot)) return false;
        links = snapshot;
        return true;
    }
    synchronized boolean transports(long ticket, Object current, int mask) {
        if (!accepts(ticket) || !Objects.equals(path, current) || knownTransports && transports == mask) return false;
        transports = mask;
        knownTransports = true;
        return true;
    }
}
