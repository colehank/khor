// Disposable native Lab only. Real AppKit/WKWebView and Tauri commands on the
// Lab's private store; no mocked IPC, production credentials or model calls.
async function maturityProbe() {
  const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
  const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
  const until = async (test, label) => {
    const end = performance.now() + 5000;
    while (performance.now() < end) { if (test()) return; await frame(); }
    throw Error(label);
  };
  const visible = node => node && !node.closest('[inert],[aria-hidden="true"]') && node.getClientRects().length;
  const seat = key => [...document.querySelectorAll(`[data-landing="${key}"]`)].map(node=>node.closest('[role="tab"]')).find(visible);
  window.nativeMaturityStage='navigation-mount';
  const folded=[...document.querySelectorAll('[data-landing-current]')].find(visible);
  if (folded) folded.click();
  await until(() => ['devices','sessions','quota','workspaces'].every(seat), 'Root navigation did not mount');
  const invoke = (command, args) => window.__TAURI_INTERNALS__.invoke(command, args);
  window.nativeMaturityStage='native-backend';
  const first = await invoke('devices');
  if (!Array.isArray(first) || !first.some(device => device.me)) throw Error('Real private-store backend unavailable');
  const gaps = [], switches = []; let running = true, previous = performance.now();
  const watch = now => { gaps.push(now - previous); previous = now; if (running) requestAnimationFrame(watch); };
  requestAnimationFrame(watch);
  window.nativeMaturityStage='private-fence';
  const held = await fetch('/lab/native-fence').then(response => response.json());
  if (held !== true) throw Error('Private-store contention fixture was not admitted');
  const began = performance.now();
  window.nativeMaturityStage='concurrent-native-reads';
  const results = await Promise.all(Array.from({length:8}, () => invoke('devices')));
  const fencedMs = performance.now() - began;
  if (results.some(rows => !Array.isArray(rows) || !rows.some(row => row.me))) throw Error('A contended native read failed');
  window.nativeMaturityStage='root-navigation';
  // Pressing the already selected wide tab intentionally folds its sidebar.
  // Start with the next section so every recorded activation is a switch.
  const keys=['devices','sessions','quota','workspaces'];
  const selected=keys.findIndex(key=>seat(key)?.getAttribute('aria-selected')==='true');
  for (let step=1;step<=24;step++) {
    const key=keys[(selected+step+keys.length)%keys.length];
    const tab = seat(key); if (!tab) throw Error('Navigation seat disappeared: ' + key);
    const start = performance.now(); tab.click();
    await until(() => seat(key)?.getAttribute('aria-selected') === 'true', 'Root navigation did not select ' + key);
    await frame(); await frame(); switches.push({key, ms: performance.now() - start});
    await wait(50);
  }
  running = false;
  if (document.querySelector('[data-cannot-reach]')) throw Error('Private native navigation reported an unreachable host');
  if (gaps.length < 15) throw Error('Native rendering frames did not continue during reads and navigation');
  gaps.sort((a,b) => a-b);
  return {nativeBackend:true, privateFenceMs:350, concurrentReads:results.length, fencedMs,
    switches, frameGapP95:gaps[Math.floor(gaps.length*.95)], maxFrameGap:Math.max(...gaps)};
}
