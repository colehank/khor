import {createLiquidGlassBackdrop} from 'simple-liquid-glass/backdrop';
import {createWebGLSurface, type WebGLSurfaceOptions} from 'simple-liquid-glass/webgl';

// One bounded section cache per conversation, shared by the writing surface
// and navigation. The library owns snapshots, frame scheduling and refraction;
// this adapter owns only Khor's DOM and material lifecycle.
const CACHE_BYTES = 16 * 1024 * 1024;
const TARGETS = '[data-session-header] > [data-glass-circle], [data-session-header] > [data-deck-pill], [data-conversation-composer] [data-chat-box]';

function optics(element: HTMLElement, output: HTMLElement): WebGLSurfaceOptions {
  const css = getComputedStyle(element);
  const width = element.offsetWidth, height = element.offsetHeight;
  const radius = Math.min(parseFloat(css.borderTopLeftRadius) || 0, width / 2, height / 2);
  const blur = Number(css.getPropertyValue('--glass-blur').match(/blur\(([\d.]+)/)?.[1]) || 0;
  const rim = Math.min(parseFloat(css.getPropertyValue('--gap-in')) || 0, width / 4, height / 4);
  const feather = parseFloat(css.getPropertyValue('--gap-xxs')) || 0;
  // Only the perimeter needs the refracted duplicate. The centre continues
  // to use the compositor's live blur, including while a section is captured.
  const mask = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}"><defs><filter id="soft"><feGaussianBlur stdDeviation="${feather}"/></filter><mask id="rim"><rect width="100%" height="100%" fill="white"/><rect x="${rim}" y="${rim}" width="${Math.max(0,width-rim*2)}" height="${Math.max(0,height-rim*2)}" rx="${Math.max(0,radius-rim)}" fill="black" filter="url(#soft)"/></mask></defs><rect width="100%" height="100%" rx="${radius}" fill="white" mask="url(#rim)"/></svg>`;
  output.style.maskImage = `url("data:image/svg+xml,${encodeURIComponent(mask)}")`;
  return {
    optics: 'liquidgl', map: '', scale: 0, dispersion: 0, specular: 0, classic: false,
    radius, blur, saturation: 100, shadow: false, maxScale: 1.5,
    // A flat centre and a shallow bevel. Khor supplies the neutral tint/rim;
    // no animated highlight, cursor wobble or whole-panel magnification.
    liquidGL: {refraction: 0, bevelDepth: 0.018, bevelWidth: 0.14, frost: 0, aberration: 0.005, specular: false},
  };
}

/** Decorate existing conversation controls without replacing their DOM,
 * focus/gesture owners, measured boxes or the virtualizer's scroll origin. */
export function conversationLiquidGlass(composer: HTMLElement) {
  const scope = composer.closest<HTMLElement>('[data-session-screen]')
    ?? composer.closest<HTMLElement>('[data-chat-surface]');
  if (!scope) return () => {};
  const reduced = matchMedia('(prefers-reduced-transparency: reduce)');
  let disposed = false, unavailable = false, frame = 0;
  let root: HTMLElement | null = null;
  let capture: ReturnType<typeof createLiquidGlassBackdrop> | undefined;
  const surfaces = new Map<HTMLElement, {refresh: () => void; destroy: () => void}>();
  const clear = () => {
    for (const surface of surfaces.values()) surface.destroy();
    surfaces.clear();
    capture?.destroy(); capture = undefined;
    root?.removeAttribute('data-khor-glass-backdrop'); root = null;
  };
  const sync = () => {
    frame = 0;
    if (disposed) return;
    const visible = (element: HTMLElement) => element.getBoundingClientRect().width > 0
      && getComputedStyle(element).visibility !== 'hidden';
    const column = [...scope.querySelectorAll<HTMLElement>('[data-chat-column]')].find(visible);
    // Virtual rows are separate capture sections. A virtual spacer/total
    // height must never become one giant, downscaled history bitmap.
    const next = column?.querySelector<HTMLElement>(':scope > [data-virtual-list]') ?? column;
    if (unavailable || document.hidden || reduced.matches || !visible(composer) || !next || !next.getBoundingClientRect().width || !scope.getBoundingClientRect().height) {
      clear(); return;
    }
    if (root !== next) {
      clear(); root = next;
      root.setAttribute('data-khor-glass-backdrop', '');
      capture = createLiquidGlassBackdrop(root, {maxCacheBytes: CACHE_BYTES});
    }
    const targets = new Set([...scope.querySelectorAll<HTMLElement>(TARGETS)].filter(visible));
    for (const [element, surface] of surfaces) if (!targets.has(element)) {
      surface.destroy(); surfaces.delete(element);
    }
    for (const element of targets) {
      if (surfaces.has(element)) continue;
      const output = document.createElement('span');
      output.setAttribute('data-khor-glass-layer', '');
      output.setAttribute('aria-hidden', 'true');
      element.append(output);
      let ready = false, active = false;
      const state = () => { element.dataset.khorGlass = ready && active ? 'webgl' : 'fallback'; };
      const binding = capture!.register(element, value => { ready = value; state(); });
      let engine: ReturnType<typeof createWebGLSurface> | undefined;
      try {
        engine = createWebGLSurface(element, output, binding.canvas, optics(element, output), status => {
          active = status === 'active'; state();
          if (status === 'webgl-unavailable') { unavailable = true; schedule(); }
        });
      } catch {
        // CSS material remains usable when GPU creation is unavailable.
        unavailable = true; binding.release(); output.remove(); clear(); return;
      }
      const resize = new ResizeObserver(() => engine?.update(optics(element, output)));
      resize.observe(element);
      surfaces.set(element, {
        refresh: () => { engine?.update(optics(element, output)); binding.refresh(); },
        destroy: () => {
          resize.disconnect(); engine?.destroy(); binding.release(); output.remove();
          delete element.dataset.khorGlass;
        },
      });
    }
  };
  const schedule = () => { if (!disposed && !frame) frame = requestAnimationFrame(sync); };
  const changed = new MutationObserver(records => {
    // The GPU's presentation canvas is not a product DOM change.
    if (records.some(record => !(record.target instanceof Element) || !record.target.closest('[data-khor-glass-layer]'))) schedule();
  });
  changed.observe(scope, {subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'hidden', 'data-content-mode']});
  const theme = new MutationObserver(() => { for (const surface of surfaces.values()) surface.refresh(); });
  theme.observe(document.documentElement, {attributes: true, attributeFilter: ['data-theme', 'data-material', 'class']});
  const size = new ResizeObserver(schedule); size.observe(scope);
  document.addEventListener('visibilitychange', schedule);
  reduced.addEventListener('change', schedule);
  sync();
  return () => {
    disposed = true; cancelAnimationFrame(frame); changed.disconnect(); theme.disconnect(); size.disconnect();
    document.removeEventListener('visibilitychange', schedule); reduced.removeEventListener('change', schedule);
    clear();
  };
}
