import {useEffect, useMemo, useState} from 'react';
import type {HistoryRecordRef} from '@/gen/bindings/HistoryRecordRef';
import type {HistoryEntry} from '@/gen/bindings/HistoryEntry';
import type {HistoryTool} from '@/gen/bindings/HistoryTool';
import type {ToolPosition} from '@/gen/bindings/ToolPosition';
import {historyApi} from '@/lib/history-api';
import {historyReadAuthorityChanged} from '@/lib/history-read-retry';
import {toolPosition, toolPositionKey} from '@/lib/history-tools';
import {HISTORY_CACHE_LIMITS, historyRecordHidden} from '@/lib/history-window';
import type {projectHistory} from '@/lib/history-paint';
import {useHistoryForeground} from './use-history-foreground';

type Projection = ReturnType<typeof projectHistory>;
type Fact = {range: ToolPosition; tools: HistoryTool[]};
type RangeState = {
  owner: string;
  snapshot?: string | null;
  sourceBytes: number;
  facts: ReadonlyMap<string, Fact | null>;
};
const noReferences: readonly HistoryRecordRef[] = [];
const rangeKey = (ref: HistoryRecordRef) => toolPositionKey(toolPosition(ref));

// The index certifies a whole physical record, even if the request saw
// only its last bytes. Both windows are in source order. Match all newly
// prepended slices before rendering so a folded turn keeps its media and key.
function knownRanges(references: readonly HistoryRecordRef[], previous: RangeState, sameSnapshot: boolean) {
  const ranges = [...new Set(previous.facts.values())].filter((fact): fact is Fact => !!fact);
  const facts = new Map<string, Fact | null>();
  let index = 0;
  for (const ref of references) {
    while (index < ranges.length && ranges[index].range.end <= ref.start) index++;
    const fact = ranges[index];
    const key = rangeKey(ref);
    if (fact && historyRecordHidden(ref, [fact.range])) facts.set(key, fact);
    else if (sameSnapshot && previous.facts.get(key) === null) facts.set(key, null);
  }
  return facts;
}

/** Resolve verified tool and control records before falling back to a content preview. */
export function useHistoryToolRanges(id: string, binding: string | null, epoch: number,
  projection: Projection | undefined, snapshot: string | null | undefined, sourceBytes = 0) {
  const visible = useHistoryForeground();
  const references = projection?.references ?? noReferences;
  const owner = JSON.stringify([id,binding,epoch]);
  const selection = useMemo(() => references.map(rangeKey).join(';'), [references]);
  const [state, setState] = useState<RangeState>({owner,sourceBytes,facts:new Map()});
  const reusable = state.owner === owner && (state.snapshot === snapshot ||
    state.sourceBytes > 0 && sourceBytes >= state.sourceBytes);
  const known = useMemo(() => reusable ? knownRanges(references, state, state.snapshot === snapshot)
    : new Map<string, Fact | null>(), [references, state, reusable, snapshot]);

  useEffect(() => {
    if (!visible || !binding || !snapshot || references.every(ref => known.has(rangeKey(ref)))) return;
    const source = historyApi(id, binding);
    const stop = new AbortController();
    const facts = new Map<string, Fact | null>();
    void (async () => {
      let last: Fact | null = null;
      for (const ref of references) {
        const key = rangeKey(ref);
        if (known.has(key)) last = known.get(key) ?? null;
        else if (!last || !historyRecordHidden(ref, [last.range])) {
          const page = await source.activity(snapshot, {kind:'ranges',positions:[toolPosition(ref)]}, stop.signal);
          if (stop.signal.aborted) return;
          const range = page?.read.state === 'ready' && !page.read.more
            ? page.read.handled.find(span => historyRecordHidden(ref, [span])) : undefined;
          last = page && range ? {range, tools:page.tools} : null;
        }
        facts.set(key, last);
      }
      setState({owner,snapshot,sourceBytes,facts});
    })().catch(error => {
      if (!stop.signal.aborted && historyReadAuthorityChanged(error))
        window.dispatchEvent(new Event('khor:read-authority-changed'));
    }).finally(() => { void source.dispose(); });
    return () => { stop.abort(); void source.dispose(); };
  }, [owner,selection,binding,id,snapshot,visible,sourceBytes]);

  return useMemo(() => {
    if (!projection || !known.size) return null;
    const refs: HistoryRecordRef[] = [];
    const entries: (HistoryEntry & {tool_summary: HistoryTool})[] = [];
    const seen = new Set(projection.entries.map(entry => entry.key));
    const represented = new Set<Fact>();
    for (const ref of references) {
      const fact = known.get(rangeKey(ref));
      if (fact && represented.has(fact)) continue;
      if (!fact || projection.entries.length + entries.length + fact.tools.length > HISTORY_CACHE_LIMITS.entries) {
        refs.push(ref);
        continue;
      }
      represented.add(fact);
      for (const tool of fact.tools) {
        const summary = tool.summary, position = summary.selected;
        const key = `${position.start}:${position.item}`;
        if (seen.has(key)) continue;
        seen.add(key);
        entries.push({
          key, record:{...position,cursor:tool.selected_cursor,missing_start:false,missing_end:false},
          starts_message:false, tool_deferred:summary.detail, tool_summary:tool,
          frame:{kind:'note',update:{update:{sessionUpdate:'tool_call_update',toolCallId:summary.id,
            title:summary.title,kind:summary.kind,status:summary.status}}},
        });
      }
    }
    if (!entries.length) return refs.length === references.length ? null : {entries:projection.entries,references:refs};
    return {entries:[...projection.entries,...entries].sort((a,b) =>
      (a.record?.start ?? 0) - (b.record?.start ?? 0) || (a.record?.item ?? 0) - (b.record?.item ?? 0)), references:refs};
  }, [projection,known,references]);
}
