import { useEffect, useRef, useState, type RefObject } from "react";
import { historyTurnAtEntry, type TurnPreview } from "@/lib/history-turns";

/** Read mounted transcript rows only. Highlighting has no paging or scroll ownership. */
export function useHistoryReadingTurn(scroller: RefObject<HTMLElement | null>, entries: readonly (string | undefined)[],
  turns: readonly TurnPreview[], latest: boolean) {
  const [active, setActive] = useState<string | null>(null);
  const current = useRef({entries, turns, latest});
  current.current = {entries, turns, latest};
  const request = useRef(() => {});
  useEffect(() => {
    const pane = scroller.current;
    const column = pane?.querySelector("[data-chat-column]");
    if (!pane || !column) return;
    let frame = 0;
    const read = () => {
      frame = 0;
      const {entries, turns, latest} = current.current;
      const list = column.querySelector("[data-virtual-list]");
      if (!list || !turns.length) return;
      const viewport = pane.getBoundingClientRect();
      const line = viewport.top + pane.clientHeight * 0.2;
      let entry: string | undefined;
      for (const node of list.children) {
        if (!(node instanceof HTMLElement) || node.dataset.index === undefined) continue;
        const source = entries[Number(node.dataset.index)];
        if (!source) continue;
        const bounds = node.getBoundingClientRect();
        if (bounds.height < 1 || bounds.bottom <= viewport.top || bounds.top >= viewport.bottom) continue;
        if (entry !== undefined && bounds.top > line) break;
        entry = source;
      }
      if (entry === undefined) return;
      const tail = latest && pane.scrollHeight - pane.clientHeight - pane.scrollTop <= 1;
      setActive(tail ? turns.at(-1)!.entry : historyTurnAtEntry(turns, entry));
    };
    const schedule = () => { if (!frame) frame = requestAnimationFrame(read); };
    request.current = schedule;
    const resize = new ResizeObserver(schedule);
    resize.observe(pane);
    resize.observe(column);
    const mutation = new MutationObserver(schedule);
    mutation.observe(column, {childList:true, subtree:true, attributes:true, attributeFilter:["style", "data-index"]});
    pane.addEventListener("scroll", schedule, {passive:true});
    schedule();
    return () => {
      cancelAnimationFrame(frame);
      resize.disconnect();
      mutation.disconnect();
      pane.removeEventListener("scroll", schedule);
      request.current = () => {};
    };
  }, [scroller]);
  useEffect(() => { request.current(); }, [entries, turns, latest]);
  return active;
}
