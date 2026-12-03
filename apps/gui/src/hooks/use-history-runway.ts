import { useLayoutEffect, useRef, useState } from 'react';
import { elementScroll, type Virtualizer } from '@tanstack/react-virtual';

/** Native space reserved before an iOS pan. A measured, virtual leading row
 * trades its height for prepended history. The native origin stays put, so a
 * held finger can reach that history without a forbidden scrollTop rebase.
 * TanStack owns both measurements and compensation, through its public API. */
export function useHistoryRunway(element: HTMLElement | null, history?: {older: boolean; epoch: unknown}) {
  const active = !!history && typeof navigator !== 'undefined' &&
    (/iP(hone|ad|od)/.test(navigator.userAgent) || (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 0));
  const [, renderIdle] = useState(0);
  const instance = useRef<Virtualizer<HTMLElement, Element> | null>(null);
  const adjust = useRef(true);
  const written = useRef(0);
  const exchanging = useRef(false);
  const moving = useRef(false);
  const reserve = useRef<{epoch: unknown; size: number} | null>(null);
  const previous = useRef<{epoch: unknown; offset: number; rows: Map<string | number | bigint, {start: number; end: number}>} | null>(null);
  if (active && element && (!reserve.current || reserve.current.epoch !== history?.epoch))
    reserve.current = {epoch:history?.epoch, size:history?.older ? element.clientHeight * 32 : 0};
  useLayoutEffect(() => {
    if (!active || !element) return;
    let touch = false, timer = 0;
    const settle = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        if (touch) return;
        moving.current = false;
        renderIdle(value => value + 1);
      }, 250);
    };
    const start = () => { touch = true; moving.current = true; window.clearTimeout(timer); };
    const end = () => { touch = false; settle(); };
    const scroll = () => { moving.current = true; settle(); };
    element.addEventListener('touchstart', start, {passive:true});
    element.addEventListener('touchend', end, {passive:true});
    element.addEventListener('touchcancel', end, {passive:true});
    element.addEventListener('scroll', scroll, {passive:true});
    return () => {
      window.clearTimeout(timer); moving.current = false;
      element.removeEventListener('touchstart', start);
      element.removeEventListener('touchend', end);
      element.removeEventListener('touchcancel', end);
      element.removeEventListener('scroll', scroll);
    };
  }, [active, element]);
  const scrollTo: typeof elementScroll<HTMLElement> = (offset, options, virtualizer) => {
    const before = virtualizer.scrollElement?.scrollTop ?? 0;
    elementScroll(offset, options, virtualizer);
    if (active && !exchanging.current && options.behavior !== 'smooth')
      written.current += offset + (options.adjustments ?? 0) - before;
  };
  const reconcile = () => {
    const virtualizer = instance.current;
    const applied = written.current;
    written.current = 0;
    if (!active || !element || !history || !virtualizer || !reserve.current) return;
    const rows = virtualizer.takeSnapshot().filter(row => row.index > 0);
    const drawn = virtualizer.getVirtualItems();
    const measured = rows.find(row => drawn.some(item => item.key === row.key));
    const held = measured ? measured.start - drawn.find(item => item.key === measured.key)!.start : 0;
    const padding = virtualizer.itemSizeCache.get(virtualizer.options.getItemKey(0)) ?? reserve.current.size;
    const before = previous.current;
    if (before && before.epoch === history.epoch) {
      const overlap = rows.filter(row => before.rows.has(row.key));
      const anchor = overlap.find(row => before.rows.get(row.key)!.end > before.offset + element.clientHeight * .25) ?? overlap.at(-1);
      if (anchor) {
        const delta = anchor.start - before.rows.get(anchor.key)!.start;
        if (Math.abs(delta) > .5 && padding - delta >= 0) {
          reserve.current.size = padding - delta;
          // When the viewport is already inside the reserve, TanStack may
          // anchor that reserve rather than a message. Cancel only the
          // correction actually held by the library; the remaining exchange
          // changes native space without asking for another compensation.
          // When IO finishes after the pan, the same correction may already
          // have been written instead of held. Cancel that write as well.
          const correction = delta > 0 ? Math.max(0, Math.min(delta, held + applied))
            : Math.min(0, Math.max(delta, held + applied));
          exchanging.current = true;
          adjust.current = true;
          if (Math.abs(correction) > .5) virtualizer.resizeItem(0, padding - correction);
          adjust.current = false;
          virtualizer.resizeItem(0, reserve.current.size);
          adjust.current = true;
          exchanging.current = false;
          return;
        }
      }
    }
    reserve.current.size = padding;
    previous.current = {epoch:history.epoch, offset:element.scrollTop,
      rows:new Map(rows.map(row => [row.key, {start:row.start - held, end:row.end - held}]))};
    if (moving.current) return;
    // Renew only between gestures; source-start discovery retires the reserve.
    const target = history.older ? element.clientHeight * 32 : 0;
    if ((history.older && padding >= element.clientHeight * 16) || Math.abs(target - padding) <= .5) return;
    previous.current = null;
    reserve.current.size = target;
    exchanging.current = true;
    virtualizer.resizeItem(0, target);
    exchanging.current = false;
  };
  return {active, size:active ? reserve.current?.size ?? 0 : 0, instance, adjust, scrollTo, reconcile};
}
