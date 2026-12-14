// Each physical window must keep making successful, correct reads. Never
// combine a short phase with a long phase or a failed peer with a fast peer.
export function assessReadStability({readings, events, launchMs, seconds, renderSamples, faults}) {
    const failures = [];
    const metrics = {};
    const required = ['single_30m', 'double_sync_same_phase', 'double_sync_offset_1s'];
    if (!(seconds >= 1800)) failures.push('short smoke');
    if (!(launchMs > 0 && launchMs <= 2000)) failures.push('cold start');
    const stats = values => {
        const sorted = [...values].sort((a,b) => a-b);
        return {count:sorted.length, p50:sorted[Math.ceil(.5*sorted.length)-1]??null,
            p95:sorted[Math.ceil(.95*sorted.length)-1]??null, max:sorted.at(-1)??null};
    };
    for (const phase of required) {
        for (const window of phase === 'single_30m' ? ['native'] : ['native','web']) {
            const key = phase + '/' + window;
            const samples = readings.filter(r=>r.phase===phase && r.window===window);
            const healthy = samples.filter(r=>r.ok);
            const transport = stats(healthy.map(r=>r.duration));
            const rendered = stats(renderSamples.filter(r=>r.window===window && r.phase===phase).map(r=>r.duration));
            const errors = samples.length - healthy.length;
            metrics[key] = {transport,rendered,errors};
            if (errors || transport.count<100 || transport.p95>500 ||
                rendered.count<100 || rendered.p95>500) failures.push(key);
        }
    }
    const release = events.find(e=>e.operation==='lock_released')?.at;
    const recovery = readings.find(r=>r.window==='native' && r.ok && r.at>=release && !r.stale);
    const recoveryMs = recovery ? recovery.at-release : null;
    if (recoveryMs===null || recoveryMs>5000) failures.push('automatic GUI recovery');
    for (const action of ['navigation_depart','navigation_return','lock_held','lock_released']) {
        if (!events.some(e=>e.operation===action)) failures.push('missing '+action);
    }
    if (faults.length) failures.push('window, notification or navigation failure');
    return {metrics,launchMs,recoveryMs,failures,passed:!failures.length};
}
