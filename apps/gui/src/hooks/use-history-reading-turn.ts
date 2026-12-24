import { useEffect, useRef, useState, type RefObject } from "react";
import { historyTurnAtEntry, type TurnPreview } from "@/lib/history-turns";
import {historyViewportFrame} from '@/lib/history-viewport';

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
    const {schedule, cancel} = historyViewportFrame(pane, read => {
      const {entries, turns, latest} = current.current;
      const list = column.querySelector("[data-virtual-list]");
      if (!list || !turns.length) return;
      const {entry,tail}=read(latest, entries);
      if (entry === undefined) return;
      setActive(tail ? turns.at(-1)!.entry : historyTurnAtEntry(turns, entry));
    });
    request.current = schedule;
    const resize = new ResizeObserver(schedule);
    resize.observe(pane);
    resize.observe(column);
    const mutation = new MutationObserver(schedule);
    // Row transforms are written directly by the virtualizer during scrolling.
    // They do not change the reading turn. Observing style mutations here made
    // every scroll sample schedule another viewport scan on long histories.
    mutation.observe(column, {childList:true, subtree:true});
    pane.addEventListener("scroll", schedule, {passive:true});
    schedule();
    return () => {
      cancel();
      resize.disconnect();
      mutation.disconnect();
      pane.removeEventListener("scroll", schedule);
      request.current = () => {};
    };
  }, [scroller]);
  useEffect(() => { request.current(); }, [entries, turns, latest]);
  return active;
}
