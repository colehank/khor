import type { HistoryPage } from '@/gen/bindings/HistoryPage';
import type { HistoryEntry } from '@/gen/bindings/HistoryEntry';
import type { HistoryRecordRef } from '@/gen/bindings/HistoryRecordRef';
export const HISTORY_CACHE_LIMITS = { pages: 8, entries: 512, bytes: 2 * 1024 * 1024 } as const;
const PAGE_BYTES = 512 * 1024;
export type HistoryDirection = 'tail' | 'older' | 'newer';
type CachedHistoryPage=HistoryPage&{checkpoints?:{newer:string;entries:string[]}[]};
export type HistoryWindow = {
  pages: CachedHistoryPage[];
  older: string | null;
  newer: string | null;
  latest: boolean;
};
export const EMPTY_HISTORY_WINDOW: HistoryWindow = { pages: [], older: null, newer: null, latest: true };
/** Filling a short viewport must not evict the live tail. Reserve one maximum
 * page before speculative reads; an explicit reader gesture can move the window. */
export function historyWindowHasRoom(window:HistoryWindow){
  return window.pages.length<HISTORY_CACHE_LIMITS.pages
    &&window.pages.reduce((count,page)=>count+page.entries.length,0)<=HISTORY_CACHE_LIMITS.entries-128
    &&window.pages.reduce((bytes,page)=>bytes+page.encoded_bytes,0)<=HISTORY_CACHE_LIMITS.bytes-PAGE_BYTES;
}
export function canPrefetchOlder(window:HistoryWindow,readingLatest:boolean,readerUp=false){
  return !window.latest||!readingLatest||readerUp||historyWindowHasRoom(window);
}
/** Keep the actual opaque cursor in the prefetch identity. A boolean
 * permission is shared by every older page and would stop after one read. */
export function historyPrefetchTarget(window:HistoryWindow,nearTop:boolean,nearBottom:boolean,readingLatest:boolean,readerUp=false,readerDown=false){
 if(readerDown)return nearBottom&&!window.latest&&window.newer!==null
  ?{direction:'newer' as const,cursor:window.newer}:null;
 if(readerUp)return nearTop&&window.older!==null
  ?{direction:'older' as const,cursor:window.older}:null;
 // Only the initial live tail fills speculatively. A positioned historical
 // page can expose both edges; its layout is not a request to leave it.
 if(readingLatest&&window.latest&&nearTop&&window.older!==null&&historyWindowHasRoom(window))
  return {direction:'older' as const,cursor:window.older};
 return null;
}
function referenceKey(reference: HistoryRecordRef) { return `${reference.start}:${reference.item ?? 'record'}`; }
function pageHasContent(page: HistoryPage) { return page.entries.length > 0 || page.references.length > 0; }
function exceedsBudget(pages: HistoryPage[]) {
  return pages.length > HISTORY_CACHE_LIMITS.pages
    || pages.reduce((count, page) => count + page.entries.length, 0) > HISTORY_CACHE_LIMITS.entries
    || pages.reduce((bytes, page) => bytes + page.encoded_bytes, 0) > HISTORY_CACHE_LIMITS.bytes;
}
/** A server may send tiny pages while a reply streams. Pack only proven
 * contiguous body pages; keep wire-size and cache-size bounds unchanged.
 * Reference-only ranges retain their replacement semantics below. */
function packHistoryPages(source:CachedHistoryPage[],connected?:'older'|'newer'):CachedHistoryPage[]{
 const packed:CachedHistoryPage[]=[];
 for(const [index,right] of source.entries()){
  const left=packed.at(-1);
  // Native before/after cursors can name the same boundary with different
  // record positions. The serialized request, not decoding cursor internals,
  // proves adjacency at the newly admitted edge.
  const adjacent=left&&(left.newer===right.older
   ||(connected==='older'&&index===1)||(connected==='newer'&&index===source.length-1));
  if(left&&adjacent&&left.entries.length&&right.entries.length
   &&left.entries.length+right.entries.length<=128
   &&left.references.length+right.references.length<=256
   &&left.encoded_bytes+right.encoded_bytes<=PAGE_BYTES){
   packed[packed.length-1]={...right,older:left.older,reset:false,
    entries:[...left.entries,...right.entries],references:[...left.references,...right.references],
    checkpoints:[...(left.checkpoints??[{newer:left.newer,entries:left.entries.map(entry=>entry.key)}]),
     ...(right.checkpoints??[{newer:right.newer,entries:right.entries.map(entry=>entry.key)}])],
    encoded_bytes:left.encoded_bytes+right.encoded_bytes};
  }else packed.push(right);
 }
 return packed;
}
/** Resume from the original wire page, even after small pages were packed.
 * A packed page's far edge may be many responses past the visible entry. */
export function historyResumeCursor(window:HistoryWindow,entry:string):string|null{
 const page=window.pages.find(page=>page.entries.some(candidate=>candidate.key===entry));
 return page?.checkpoints?.find(checkpoint=>checkpoint.entries.includes(entry))?.newer??page?.newer??null;
}
type SourceText = {entry:HistoryEntry; start:number; end:number; kind:string; indexed:boolean};

function sourceText(entry: HistoryEntry): SourceText | null {
  const ref = entry.record;
  if (!ref || ref.item !== 0 || ref.missing_start || ref.missing_end || entry.frame.kind !== 'note') return null;
  const update = (entry.frame.update as {update?:{sessionUpdate?:string;content?:{type?:string}}})?.update;
  if (update?.content?.type !== 'text' || !['agent_message_chunk','user_message_chunk','agent_thought_chunk'].includes(update.sessionUpdate ?? '')) return null;
  const end = entry.source_end ?? entry.message?.block_end;
  return {entry,start:ref.start,end:end ?? ref.end,kind:update.sessionUpdate!,indexed:end !== undefined};
}

function covered(whole:SourceText, part:SourceText) {
  return whole.indexed && whole.kind === part.kind && whole.start <= part.start && whole.end >= part.end;
}

/** An index can cover several raw records returned by an older or temporarily
 * unavailable owner. Record ranges decide which copy survives, even if the
 * cursor landed in the middle of the growing message. */
function reconcileHistoryText(old: CachedHistoryPage[], page: HistoryPage, direction: 'older' | 'newer') {
  const retired = new Set<HistoryEntry>(), shadowed = new Set<HistoryEntry>();
  const all = old.flatMap(part => part.entries);
  const indexed = (entry:HistoryEntry) => entry.source_end !== undefined || !!entry.message;
  if (page.entries.some(indexed) || all.some(indexed)) {
    const previous = all.map(sourceText).filter((value): value is SourceText => !!value);
    let left = 0;
    for (const entry of page.entries) {
      const incoming = sourceText(entry);
      if (!incoming) continue;
      while (left < previous.length && previous[left].end <= incoming.start) left++;
      for (let j = left; j < previous.length && previous[j].start < incoming.end; j++) {
        const retained = previous[j];
        const replace = covered(incoming,retained), keep = covered(retained,incoming);
        if (replace && (!keep || direction === 'newer')) retired.add(retained.entry);
        else if (keep) shadowed.add(incoming.entry);
      }
    }
  }
  // Opaque keys can also refresh an older source without byte coverage.
  const last = old.at(-1)?.entries.at(-1), first = page.entries[0];
  if (direction === 'newer' && last && first?.key === last.key && !shadowed.has(first)) retired.add(last);

  const source: CachedHistoryPage[] = direction === 'older' ? [page,...old] : [...old,page];
  if (!retired.size && !shadowed.size) return source;
  const pages: CachedHistoryPage[] = [];
  for (const original of source) {
    const removed = original === page ? shadowed : retired;
    const entries = original.entries.filter(entry => !removed.has(entry));
    if (entries.length === original.entries.length) { pages.push(original); continue; }
    if (!entries.length && !original.references.length) continue;
    const {checkpoints:prior, ...wire} = original;
    const keys = new Set(entries.map(entry => entry.key));
    const checkpoints = prior?.map(c => ({...c, entries:c.entries.filter(key => keys.has(key))}))
      .filter(c => c.entries.length);
    // Old cursor/header overhead disappears along with superseded revisions.
    const retained = {...wire, entries};
    const encoded_bytes = new TextEncoder().encode(JSON.stringify(retained)).length;
    pages.push({...retained, encoded_bytes, checkpoints});
  }
  const firstPage = pages[0], lastPage = pages.at(-1);
  if (firstPage && firstPage.older !== source[0].older) pages[0] = {...firstPage, older:source[0].older};
  if (lastPage && lastPage.newer !== source.at(-1)!.newer)
    pages[pages.length - 1] = {...pages.at(-1)!, newer:source.at(-1)!.newer};
  return pages;
}
/** Admit a bounded wire page before folding or rendering any of its entries. */
export function receiveHistoryPage(window: HistoryWindow, page: HistoryPage, direction: HistoryDirection,requestedCursor?:string|null): HistoryWindow {
  if (!Number.isSafeInteger(page.encoded_bytes) || page.encoded_bytes < 0 || page.encoded_bytes > PAGE_BYTES
    || page.entries.length > 128 || page.references.length > 256)
    throw new Error('History page exceeds its declared budget');
  if (direction === 'tail' || page.reset) {
    return { pages: [page], older: page.older, newer: page.newer, latest: !page.has_more };
  }
  if (!pageHasContent(page)) {
    return { ...window, older: direction === 'older' ? page.older : window.older,
      newer: direction === 'newer' ? page.newer : window.newer,
      latest: direction === 'newer' ? !page.has_more : window.latest };
  }
  let pages = reconcileHistoryText(window.pages, page, direction);
  // A growing, unfinished record replaces its previous reference-only page.
  // Preserve the original backward cursor while updating the pending range.
  if (direction === 'newer' && page.entries.length === 0 && window.pages.length) {
    const last = window.pages.at(-1)!;
    const keys = new Set(page.references.map(referenceKey));
    if (last.entries.length === 0 && last.references.length > 0 && last.references.every(reference => keys.has(referenceKey(reference)))) {
      pages = [...window.pages.slice(0, -1), { ...page, older: last.older }];
    }
  }
  const connected=requestedCursor!==undefined&&requestedCursor===(direction==='older'?window.older:window.newer);
  pages=packHistoryPages(pages,connected?direction:undefined);
  let evictedNewer = false;
  let evictedOlder = false;
  while (pages.length > 1 && exceedsBudget(pages)) {
    if (direction === 'older') {
      pages.pop();
      evictedNewer = true;
    }
    else {
      pages.shift();
      evictedOlder = true;
    }
  }
  return { pages, older: direction === 'older' ? page.older : evictedOlder ? pages[0]?.older ?? null : window.older,
    newer: direction === 'newer' ? page.newer : evictedNewer ? pages.at(-1)?.newer ?? null : window.newer,
    latest: direction === 'older' ? window.latest && !evictedNewer : !page.has_more };
}
export function historyEntries(window: HistoryWindow): HistoryEntry[] {
  const entries = new Map<string, HistoryEntry>();
  for (const page of window.pages)
    for (const entry of page.entries)
      entries.set(entry.key, entry);
  return [...entries.values()];
}
export function historyReferences(window: HistoryWindow): HistoryRecordRef[] {
  const references = new Map<string, HistoryRecordRef>();
  for (const page of window.pages)
    for (const reference of page.references)
      references.set(referenceKey(reference), reference);
  const parsed = historyEntries(window).flatMap(entry => entry.record ? [entry.record] : []);
  return [...references.values()].filter(reference => !parsed.some(record =>
    record.missing_start === false && record.missing_end === false
      && record.start <= reference.start && record.end >= reference.end
      && (reference.item === null || record.item === reference.item)))
    .sort((a, b) => a.start - b.start);
}
