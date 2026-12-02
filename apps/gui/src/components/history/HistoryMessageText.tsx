import { useEffect, useRef, useState, type ReactNode } from 'react';
import { gui } from '@/gen/catalog';
import { historyApi } from '@/lib/history-api';
import { MessageTooLarge, readHistoryMessage, type MessageCoverage } from '@/lib/history-message';
import { admitHistoryRecord, retainHistoryRecord } from '@/lib/history-record-budget';
import { Button } from '@/components/ui/button';
import { Markdown } from '@/components/Markdown';

export function HistoryMessageText({id, binding, coverage, text, children}: {
  id: string; binding: string; coverage: MessageCoverage; text: string; children: (text: string) => ReactNode;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [visible, setVisible] = useState(false);
  const [height, setHeight] = useState(0);
  const [attempt, setAttempt] = useState(0);
  const [result, setResult] = useState<{end:number; text?:string; error?:'large'|'read'}>();
  const held = useRef<{end:number; release:()=>void} | undefined>(undefined);
  const { range } = coverage;
  const inline = coverage.contiguous && coverage.from === range.start && range.block_end === range.end;
  const available = inline ? text : undefined;
  const latest = useRef(range);
  latest.current = range;

  useEffect(() => {
    const node = box.current;
    if (!node) return;
    const observer = new IntersectionObserver(([entry]) => {
      if (!entry.isIntersecting) setHeight(node.getBoundingClientRect().height);
      setVisible(entry.isIntersecting);
    }, {root:node.closest('[data-chat-scroll]'),rootMargin:'100% 0px'});
    observer.observe(node);
    return () => observer.disconnect();
  }, []);

  useEffect(() => () => { held.current?.release(); held.current = undefined; }, []);
  useEffect(() => {
    if (!visible) {
      held.current?.release(); held.current = undefined;
      setResult(undefined);
      return;
    }
    const snapshot = latest.current;
    if (held.current?.end === snapshot.end) return;
    const remember = (body:string) => {
      held.current?.release(); held.current = undefined;
      held.current = {end:snapshot.end, release:retainHistoryRecord(body)};
      setResult({end:snapshot.end,text:body});
    };
    if (available !== undefined) {
      // The page itself already owns this text. Retain its visible revision
      // across a subsequent eviction so the same bubble never collapses.
      try { remember(available); } catch { setResult(undefined); }
      return;
    }
    const controller = new AbortController(), source = historyApi(id,binding);
    void (async () => {
      const leave = await admitHistoryRecord(controller.signal);
      try {
        const body = await readHistoryMessage(source, snapshot, controller.signal);
        if (!controller.signal.aborted) remember(body);
      } finally { leave(); }
    })().catch(error => {
      if (!controller.signal.aborted) setResult({end:snapshot.end,error:error instanceof MessageTooLarge ? 'large':'read'});
    }).finally(() => { void source.dispose(); });
    return () => { controller.abort(); void source.dispose(); };
  }, [id,binding,range.start,range.end,visible,available,attempt]);

  const current = result?.end === range.end ? result : undefined;
  const body = available ?? (!current?.error ? result?.text : undefined);
  return <div ref={box} className="min-h-touch" data-history-message={range.start} aria-busy={visible && !inline && !current} style={{minHeight:!inline && !visible ? height || undefined : undefined}}>
    {body !== undefined ? children(body) : current?.error === 'large' ? <>
      <p role="status" className="text-caption text-muted-foreground">{gui.history_message_too_large}</p>
      <Markdown text={text}/>
    </> : current?.error ? <p role="status" className="text-caption text-muted-foreground">
      {gui.history_read_failed} <Button size="sm" variant="ghost" onClick={()=>setAttempt(value=>value+1)}>{gui.region_retry}</Button>
    </p> : visible && <p role="status" className="text-caption text-muted-foreground">{gui.history_message_reading}</p>}
  </div>;
}
