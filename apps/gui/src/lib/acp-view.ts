/** ACP v1 display projection shared by hosted sessions and durable khor turns. */
export type AcpDiff = { path: string; old: string | null; next: string };
export type AcpPatch = { path: string; text: string };
export type AcpTool = {
  presentation?:import('@/gen/bindings/ToolPresentation').ToolPresentation;
  deferred?:boolean;
  sourceRecords?:import('@/gen/bindings/HistoryRecordRef').HistoryRecordRef[];
  sourceTool?:import('@/gen/bindings/HistoryTool').HistoryTool;
  toolChange?:{content:boolean;output:boolean;locations:boolean;clear:boolean};
  name?:string;
  id: string; title: string; kind: string; status: string; raw: unknown;
  locationLines?:Partial<Record<string,number>>;
  where: string[]; diff: AcpDiff | null; out: string | null;
  diffs?: AcpDiff[]; patches?: AcpPatch[]; media?:AcpResource[];
  commandAction?: { type: "read" | "listFiles" | "search"; subject: string | null };
};
export type AcpCompaction = {who:"compaction";id:string;status:string;summary:(string | AcpResource)[];error:string|null};
export type AcpResource = {who:"resource";author?:"user"|"agent"|"thought";messageId?:string;kind:string;name:string;uri?:string;data?:string;mime?:string;audience?:string[]};
export type AcpPlan={who:"plan";entries:{content:string;status:string}[]};
export type MessageSemantic='reasoning_summary'|'commentary'|'partial_answer'|'final_answer'|'answer';
export type AcpItem = AcpPlan | AcpCompaction | AcpResource | { who: "user" | "agent" | "thought"; text: string; messageId?: string; semantic?: MessageSemantic } | (AcpTool & { who: "tool" });

/** Sender comes from the message envelope, never a content audience hint. */
export function isUserMessage(item:{who:string;author?:unknown}):boolean{
 return item.who==='user'||item.who==='resource'&&item.author==='user';
}

// Count the JSON data's actual two-space display before materializing it.
// Transport values are plain JSON; non-JSON/cyclic input cannot claim a
// complete bounded projection. The normal renderer retains JSON.stringify.
function prettyInputFits(value: unknown, limit: number): boolean {
  let bytes = 0;
  const add = (size: number) => (bytes += size) <= limit;
  const string = (text: string) => {
    if (!add(2)) return false;
    for (const char of text) {
      const point = char.codePointAt(0)!;
      const escaped = char === '"' || char === '\\' || '\b\t\n\f\r'.includes(char);
      const size = escaped ? 2 : point < 32 || (point >= 0xd800 && point <= 0xdfff) ? 6
        : point < 0x80 ? 1 : point < 0x800 ? 2 : point < 0x10000 ? 3 : 4;
      if (!add(size)) return false;
    }
    return true;
  };
  const ancestors = new Set<object>();
  const walk = (entry: unknown, depth: number): boolean => {
    if (typeof entry === 'string') return string(entry);
    if (entry === null || entry === undefined) return add(4);
    if (typeof entry === 'boolean') return add(entry ? 4 : 5);
    if (typeof entry === 'number') return add(Number.isFinite(entry) ? String(entry).length : 4);
    if (typeof entry !== 'object' || depth >= 128 || ancestors.has(entry)) return false;
    const array = Array.isArray(entry);
    if (!array && Object.getPrototypeOf(entry) !== Object.prototype && Object.getPrototypeOf(entry) !== null) return false;
    ancestors.add(entry);
    if (!add(1)) return false;
    const keys = array ? null : Object.keys(entry).filter(key => {
      const type = typeof (entry as Record<string, unknown>)[key];
      return type !== 'undefined' && type !== 'function' && type !== 'symbol';
    });
    const count = array ? entry.length : keys!.length;
    for (let index = 0; index < count; index++) {
      if ((index && !add(1)) || !add(1 + (depth + 1) * 2)) return false;
      if (keys && (!string(keys[index]) || !add(2))) return false;
      const child = array ? entry[index] : (entry as Record<string, unknown>)[keys![index]];
      if (!walk(child, depth + 1)) return false;
    }
    ancestors.delete(entry);
    return (!count || add(1 + depth * 2)) && add(1);
  };
  return walk(value, 0);
}

/** One definition of the input text used by tool rendering, copying and
 * source search. A finite budget rejects before constructing pretty JSON. */
export function toolInputText(raw: unknown, maxBytes = Infinity): {
  text: string | undefined; command: boolean; complete: boolean;
} {
  const command = raw && typeof raw === 'object' && typeof (raw as Record<string, unknown>).command === 'string'
    ? (raw as { command: string }).command : null;
  if (command !== null) {
    if (Number.isFinite(maxBytes)) {
      let bytes = 0;
      for (const char of command) {
        const point = char.codePointAt(0)!;
        bytes += point < 0x80 ? 1 : point < 0x800 ? 2 : point < 0x10000 ? 3 : 4;
        if (bytes > maxBytes) return { text: undefined, command: Boolean(command), complete: false };
      }
    }
    return { text: command, command: Boolean(command), complete: true };
  }
  if (raw !== undefined && Number.isFinite(maxBytes) && !prettyInputFits(raw, maxBytes))
    return { text: undefined, command: false, complete: false };
  return { text: JSON.stringify(raw, null, 2), command: false, complete: true };
}
type AcpBlock={_meta?:Record<string,unknown>;annotations?:{audience?:string[]};type?:string;text?:string;uri?:string;name?:string;data?:string;mimeType?:string;resource?:{text?:string;blob?:string;uri?:string;mimeType?:string}};
function contentResource(content:AcpBlock,author?:AcpResource['author']):AcpResource{
 return {who:'resource',...(author?{author}:{}),kind:content.type??'unknown',name:content.name??content.resource?.uri??content.uri??content.mimeType??'附件',uri:content.uri??content.resource?.uri,data:content.data??content.resource?.blob,mime:content.mimeType??content.resource?.mimeType,audience:content.annotations?.audience};
}
export type AcpUpdate = {
  _meta?:Record<string,unknown>;
  messageId?: string;
  compactionId?:string;summary?:AcpBlock[]|null;error?:string|null;
  sessionUpdate?: string; toolCallId?: string; name?:string|null; title?: string | null; kind?: string; status?: string;
  rawInput?: unknown; rawOutput?: unknown; locations?: { path?: string; line?: number }[];
  content?: AcpBlock | { type?: string; content?: AcpBlock; path?: string; oldText?: string | null; newText?: string }[] | null;
  entries?: { content?: string; status?: string; priority?: string }[];
};

export function messageKind(update: AcpUpdate) {
  const metadata = update._meta?.['io.khor.message']
    ?? (!Array.isArray(update.content) ? update.content?._meta?.['io.khor.message'] : undefined);
  return metadata && typeof metadata === 'object' ? (metadata as {kind?: unknown}).kind : undefined;
}

const browserPrefix = '::browser-complete{title="';

/** A browser completion directive is a recorded UI activity. Keep its source
 * text intact for chunk assembly; only a complete standalone directive gets
 * this presentation. Quoted examples and malformed input stay ordinary prose. */
export function browserCompletionTitle(text: string): string | undefined {
  const value = text.trimStart();
  if (!value.startsWith(browserPrefix)) return;
  const directive = value.trimEnd();
  if (!directive.endsWith('"}')) return;
  try {
    const title: string = JSON.parse(directive.slice(browserPrefix.length - 1, -1));
    return title.trim() || undefined;
  } catch { return; }
}

/** Hold an unfinished control message only while it is the streaming tail.
 * A completed malformed message remains visible for diagnosis. */
export function pendingBrowserCompletion(text: string): boolean {
  const value = text.trimStart();
  if (value.length <= browserPrefix.length) return !!value && browserPrefix.startsWith(value);
  return value.startsWith(browserPrefix) && /^(?:[^"\\\r\n]|\\[^\r\n])*(?:\\|")?$/.test(value.slice(browserPrefix.length));
}

function isBrowserActivity(item: AcpItem) {
  return item.who === "agent" && browserCompletionTitle(item.text) !== undefined;
}

/** The Codex app server parses simple shell actions. Use its facts for
 * display and leave mixed or unknown commands under the original tool kind. */
function codexCommandAction(raw: Record<string, unknown>, kind: AcpUpdate["kind"]): AcpTool["commandAction"] {
  if ((kind && kind !== "execute") || raw.type !== "commandExecution" ||
    !Array.isArray(raw.commandActions) || raw.commandActions.length !== 1) return;
  const action = raw.commandActions[0] as { type?: unknown; name?: unknown; path?: unknown; query?: unknown } | null;
  if (!action || (action.type !== "read" && action.type !== "listFiles" && action.type !== "search")) return;
  const subject = action.type === "read" ? action.name ?? action.path : action.type === "search" ? action.query ?? action.path : action.path;
  return { type: action.type, subject: typeof subject === "string" && subject.trim() ? subject : null };
}

function details(u: AcpUpdate) {
  const content = Array.isArray(u.content) ? u.content : [];
  const diffs: AcpDiff[] = content.filter((c) => c.type === "diff" && typeof c.newText === "string").map((c) => ({ path: c.path ?? "", old: c.oldText ?? null, next: c.newText! }));
  const raw = u.rawOutput && typeof u.rawOutput === "object" ? u.rawOutput as Record<string, unknown> : {};
  // Codex supplies unified patches, not full before/after files. Preserve that
  // distinction instead of treating a patch fragment as a complete new file.
  const patches: AcpPatch[] = (Array.isArray(raw.changes) ? raw.changes : []).filter((c) => c && typeof c.path === "string" && typeof c.diff === "string").map((c) => ({ path: c.path, text: c.diff }));
  const texts = content.flatMap((c) => c.type === "content" && c.content?.type === "text" && typeof c.content.text === "string" ? [c.content.text] : c.type==='content'&&typeof c.content?.resource?.text==='string'?[c.content.resource.text]:[]);
  let media=content.flatMap(c=>c.type==='content'&&c.content&&c.content.type!=='text'?[contentResource(c.content)]:[]);
  // Earlier Codex adapters retained generated pixels/MCP media only in the
  // original app-server item. Replay them without rewriting that recording.
  if(!media.length&&raw.type==='imageGeneration'&&typeof raw.result==='string'&&raw.result){
    media=[{who:'resource',kind:'image',name:'result.png',mime:'image/png',data:raw.result,uri:typeof raw.savedPath==='string'?raw.savedPath:undefined}];
  }else if(!media.length&&raw.type==='mcpToolCall'){
    const result=raw.result&&typeof raw.result==='object'?raw.result as Record<string,unknown>:{};
    media=(Array.isArray(result.content)?result.content:[]).flatMap(block=>block&&typeof block==='object'&&block.type!=='text'?[contentResource(block as AcpBlock)]:[]);
  }
  const rawText = "content" in u || u.rawOutput == null ? null : typeof u.rawOutput === "string" ? u.rawOutput : JSON.stringify(u.rawOutput, null, 2);
  const commandAction = codexCommandAction(raw, u.kind);
  const presentation=raw.type==='fileChange'?{action:'edit',subject:Array.isArray(raw.changes)&&raw.changes.length===1?raw.changes[0].path:null}
   :raw.type==='imageGeneration'?{action:'imageGeneration',subject:null}:raw.type==='imageView'?{action:'imageView',subject:typeof raw.path==='string'?raw.path:null}:undefined;
  return { diffs, patches, ...(presentation?{presentation}:{}), ...(media.length?{media}:{}), ...(commandAction ? { commandAction } : {}),
    out: texts.length ? texts.join("\n") : patches.length ? null : rawText };
}

function locationLines(locations:AcpUpdate['locations']):Record<string,number>{
 return Object.fromEntries((locations??[]).flatMap(p=>p.path&&typeof p.line==='number'&&Number.isInteger(p.line)&&p.line>0&&p.line<=0xffffffff?[[p.path,p.line]]:[]));
}
export function applyAcpUpdate<T extends { who: string }>(out: (AcpItem | T)[], u: AcpUpdate, paintUser = true): boolean {
  if(u.sessionUpdate==='plan'&&Array.isArray(u.entries)){
    const plan:AcpPlan={who:'plan',entries:u.entries.filter(entry=>typeof entry.content==='string').map(entry=>({content:entry.content!,status:entry.status??'pending'}))};
    for(let index=out.length-1;index>=0;index--){
      if(isUserMessage(out[index])||out[index].who==='boundary')break;
      if(out[index].who==='plan'){out[index]=plan;return true;}
    }
    out.push(plan);return true;
  }
  if ((u.sessionUpdate==='compaction_update'||u.sessionUpdate==='compaction_summary_chunk')&&u.compactionId) {
    const at=out.findIndex(i=>i.who==='compaction'&&'id' in i&&i.id===u.compactionId);
    const prior: AcpCompaction = at < 0
      ? {who:'compaction',id:u.compactionId,status:'in_progress',summary:[],error:null}
      : out[at] as AcpCompaction;
    const next = {...prior};
    const chunk = u.sessionUpdate === 'compaction_summary_chunk';
    const blocks = chunk && u.content && !Array.isArray(u.content) ? [u.content] : u.summary;
    if (chunk || 'summary' in u) {
      next.summary = chunk ? [...prior.summary] : [];
      for (const block of blocks ?? []) {
        if (block.type !== 'text') {
          next.summary.push(contentResource(block));
          if (block.resource?.text) next.summary.push(block.resource.text);
        } else if (block.text) {
          const last = next.summary.at(-1);
          if (typeof last === 'string') next.summary[next.summary.length - 1] = last + block.text;
          else next.summary.push(block.text);
        }
      }
    }
    if (!chunk && u.status) next.status = u.status;
    if (!chunk && 'error' in u) next.error = u.error ?? null;
    if(at<0)out.push(next);else out[at]=next;
    return true;
  }
  if (["agent_message_chunk", "agent_thought_chunk", "user_message_chunk"].includes(u.sessionUpdate ?? "")) {
    const kind=messageKind(u);
    const semantic=typeof kind==='string'&&['reasoning_summary','commentary','partial_answer','final_answer','answer'].includes(kind)?kind as MessageSemantic:undefined;
    const who = u.sessionUpdate==='user_message_chunk'?'user':semantic==='reasoning_summary'||u.sessionUpdate==='agent_thought_chunk'?'thought':'agent';
    if(who!=='user'&&['raw_reasoning','encrypted_reasoning','internal'].includes(String(kind)))return false;
    const text = !Array.isArray(u.content) && u.content?.type === "text" ? u.content.text ?? "" : "";
    if(who==='user'&&!paintUser)return false;
    if(!text){
      const c=!Array.isArray(u.content)?u.content:null;
      if(!c||c.type==='text')return false;
      out.push({...contentResource(c,who),...(typeof u.messageId==='string'?{messageId:u.messageId}:{})});
      if(c.resource?.text)out.push({who,text:c.resource.text});
      return true;
    }
    const last = out[out.length - 1];
    const messageId = typeof u.messageId === "string" ? u.messageId : undefined;
    const priorId = last && "messageId" in last ? last.messageId : undefined;
    // Omission reports no new identity; only two different explicit IDs
    // establish a message boundary. Remember a newly reported ID thereafter.
    if (last?.who === who && "text" in last && typeof last.text === "string"
      && last.semantic===semantic && (priorId === undefined || messageId === undefined || priorId === messageId))
      out[out.length - 1] = { ...last, text: last.text + text, ...(messageId === undefined ? {} : { messageId }) };
    else out.push({ who, text, ...(semantic?{semantic}:{}), ...(messageId === undefined ? {} : { messageId }) });
    return true;
  }
  if (u.sessionUpdate !== "tool_call" && u.sessionUpdate !== "tool_call_update") return false;
  if (!u.toolCallId) return false;
  const data = details(u);
  // A repeated start for the same invocation updates the original row. IDs may
  // be reused after a user/turn boundary; content boundaries alone do not reset it.
  let repeated = false;
  if (u.sessionUpdate === "tool_call") {
    for (let i = out.length - 1; i >= 0; i--) {
      const item = out[i];
      if (isUserMessage(item) || item.who === 'boundary' && 'turn' in item && item.turn) break;
      if (item.who === 'tool' && (item as AcpTool).id === u.toolCallId) { repeated = true; break; }
    }
  }
  if (u.sessionUpdate === "tool_call" && !repeated) {
    out.push({ who: "tool", id: u.toolCallId,...(u.name?{name:u.name}:{}), title: u.title ?? "", kind: u.kind ?? "other", status: u.status ?? "pending", raw: u.rawInput ?? null,
      locationLines:locationLines(u.locations),
      where: (u.locations ?? []).flatMap((l) => l.path ? [l.path] : []), diff: data.diffs[0] ?? null, ...data });
    return true;
  }
  for (let i = out.length - 1; i >= 0; i--) {
    if (out[i].who !== "tool" || (out[i] as AcpTool).id !== u.toolCallId) continue;
    const at = out[i] as AcpTool & { who: "tool" };
    const replacesContent = "content" in u;
    const clearsContent = replacesContent && (u.content == null || (Array.isArray(u.content) && u.content.length === 0));
    out[i] = { ...at,...(u.name?{name:u.name}:{}),...(data.presentation?{presentation:data.presentation}:{}), title: u.title ?? at.title, kind: u.kind ?? at.kind, status: u.status ?? at.status, raw: u.rawInput ?? at.raw,
      locationLines:u.locations?locationLines(u.locations):at.locationLines,
      where: u.locations ? u.locations.flatMap((l) => l.path ? [l.path] : []) : at.where,
      // A reported edit remains a transcript artifact when Claude replaces
      // its content with a textual execution receipt. Explicit clears remove it.
      diff: clearsContent ? null : data.diffs[0] ?? at.diff,
      diffs: clearsContent ? [] : data.diffs.length ? data.diffs : at.diffs,
      patches: u.rawOutput != null ? data.patches : at.patches,
      ...(u.kind && u.kind !== "execute" ? { commandAction: undefined } : data.commandAction ? { commandAction: data.commandAction } : {}),
      ...((replacesContent&&(at.media||data.media)||data.media?.length)?{media:data.media??[]}:{}),
      out: replacesContent || u.rawOutput != null ? data.out : at.out };
    return true;
  }
  return false;
}

/** Collapse earlier output only after completion. Streaming classification stays
 * independent: a partial reply is still public prose when the reader expands it. */
export function completedTurnProcess(items: readonly AcpItem[], separateReply = false):
  { indices: number[]; final: number } | undefined {
  let first = 0;
  for (let i = items.length - 1; i >= 0; i--) {
    if (isUserMessage(items[i])) { first = i + 1; break; }
  }
  const empty = (item: AcpItem) => (item.who === "plan" && !item.entries.length)
    || ("text" in item && !item.text.trim());
  let final = items.length;
  if (!separateReply) {
    // Locate the delivered answer past attachments and browser activities.
    // The activities still belong to the process, including trailing ones.
    let result: number | undefined;
    while (final > first) {
      const item = items[final - 1];
      if (item.who === "resource" && item.author !== "thought") result = final - 1;
      // Providers may persist the completed compaction receipt just after the
      // final answer. Walk past it to find the answer, then keep the receipt
      // in the same completed-work disclosure below.
      else if (item.who !== "compaction" && !empty(item) && !isBrowserActivity(item)) break;
      final--;
    }
    const answer = items[final - 1];
    if (answer?.who === "agent" && answer.semantic !== "commentary" && answer.semantic !== "partial_answer") {
      final--;
      let previous = final - 1;
      while (previous >= first) {
        const prior = items[previous];
        if (prior.who !== "resource" && !empty(prior) && !isBrowserActivity(prior)) {
          if (prior.who !== "agent" || prior.semantic !== answer.semantic) break;
          if (answer.semantic !== "final_answer" && (!answer.messageId || prior.messageId !== answer.messageId)) break;
          final = previous;
        }
        previous--;
      }
    } else {
      if (result === undefined) return;
      final = result;
    }
  }
  // Use the same membership for history, live receipts and child tasks.
  // Attachments are deliverables even when emitted before the final prose.
  const indices: number[] = [];
  const reply = items[final];
  let activity = reply?.who === "agent" && reply.semantic === "final_answer";
  for (let index = first; index < items.length; index++) {
    const item = items[index];
    const browser = isBrowserActivity(item);
    if (index >= final && !browser && item.who !== "compaction") continue;
    // A context compaction is part of the turn's process. Keep it in the
    // completed-work disclosure so the event is visible while the process is
    // open and disappears with the rest of the process when it is collapsed.
    // It is still a real timeline item, so a compaction-only record cannot
    // create a disclosure by itself.
    if (item.who === "resource" || empty(item)) continue;
    if (item.who === "compaction") {
      indices.push(index);
      continue;
    }
    indices.push(index);
    if (browser || item.who !== "agent" || item.semantic === "commentary" || item.semantic === "partial_answer")
      activity = true;
  }
  if (activity && indices.length) return { indices, final };
}

export function turnElapsed(start?: number | null, end?: number | null) {
  return start != null && end != null && Number.isFinite(start) && Number.isFinite(end) && end >= start
    ? end - start : undefined;
}

/** Commentary and explicit browser activities belong to the process. A later tool or
 * answer cannot retroactively turn already visible prose into progress. */
export function agentReplies<T extends AcpItem | { who: "sys" } | { who: "boundary"; turn?: string; missing?: readonly unknown[] }>(
  items: readonly T[], awaitingReply = false,
) {
  const process = new Set<T>();
  // Message operations belong to a delivered reply. The last streamed block
  // can stop growing long before the turn ends (for example, at a tool call).
  const finished = new Set<T>();
  let candidate: T | undefined;
  let latest: T | undefined;
  let startedAt: number | undefined;
  const finish = () => {
    if (candidate?.who !== 'agent') return;
    latest = candidate;
    if (candidate.semantic !== 'partial_answer') finished.add(candidate);
  };
  for (const item of items) {
    if (item.who === "agent") {
      if (!item.text.trim()) continue;
      if (isBrowserActivity(item)) { process.add(item); continue; }
      if(item.semantic==='commentary'){process.add(item);candidate=undefined;continue;}
      candidate = item;
    } else if (item.who === "tool") {
      candidate = undefined;
    } else if (isUserMessage(item) || item.who === "sys" || (item.who === "boundary" && (item.turn || item.missing))) {
      // Native histories may start the next prompt without an explicit turn end.
      const prompt = isUserMessage(item);
      if (prompt || (item.who === "boundary" && (item.turn === "EndTurn" || item.turn === "end_turn"))) finish();
      startedAt = prompt && "atMs" in item && typeof item.atMs === "number" ? item.atMs : undefined;
      candidate = undefined;
    }
  }
  // Visible public prose is never retroactively progress. For legacy streams
  // without a source phase, however, the unfinished next turn does not replace
  // the last delivered reply's marker (including after an image-only prompt).
  if (!awaitingReply) finish();
  else if (candidate?.who === 'agent' && candidate.semantic) latest = candidate;
  return { process, latest, finished, startedAt };
}

/** Status updates belong to the composer even after newer updates arrive. */
export function isRuntimeSummary(item: {who: string; semantic?: string}) {
  return item.who === "thought" && item.semantic === "reasoning_summary";
}

export function transcriptBody<T extends {who: string; semantic?: string}>(items: T[]) {
  return items.filter(item => !isRuntimeSummary(item));
}

type ActivityItem = AcpItem | { who: "ask"; answer: string | null } | { who: "sys" };

export type ToolActivity = {
  kind: "tools";
  key: string;
  indices: number[];
  tools: AcpTool[];
};
type ThoughtActivity = { kind: "thoughts"; key: string; indices: number[] };

export function groupAgentActivity(items: readonly ActivityItem[]) {
  const groups = new Map<number, ToolActivity | ThoughtActivity | { kind: "permissions"; indices: number[] }>();
  const owner = new Map<number, number>();
  let activity: ToolActivity | ThoughtActivity | undefined;
  let sourceGroup: string | undefined;
  let permissions: number[] | undefined;
  for (const [index, item] of items.entries()) {
    if (item.who !== "ask" || item.answer === null) permissions = undefined;
    if (item.who === "resource" && !isUserMessage(item)) continue;
    if ((item.who === "agent" || item.who === "thought") && !item.text.trim()) continue;
    if (isRuntimeSummary(item)) continue;
    if (item.who === "thought") {
      sourceGroup = undefined;
      if (activity?.kind !== "thoughts") {
        activity = { kind: "thoughts", key: `thought:${item.messageId ?? index}`, indices: [] };
        groups.set(index, activity);
      }
      activity.indices.push(index);
      owner.set(index, activity.indices[0]);
      continue;
    }
    if (item.who === "tool") {
      const position = item.sourceTool?.summary.group.position;
      if (position) {
        const key = `${position.start}:${position.item}`;
        if (sourceGroup !== undefined && sourceGroup !== key) activity = undefined;
        sourceGroup = key;
      }
      if (activity?.kind !== "tools") {
        activity = { kind: "tools", key: item.id, indices: [], tools: [] };
        groups.set(index, activity);
      }
      activity.indices.push(index);
      owner.set(index, activity.indices[0]);
      activity.tools.push(item);
      continue;
    }
    activity = undefined;
    sourceGroup = undefined;
    if (item.who === "ask" && item.answer !== null) {
      if (!permissions) groups.set(index, { kind: "permissions", indices: permissions = [] });
      permissions.push(index);
      owner.set(index, permissions[0]);
    }
  }
  return { groups, owner };
}

export function activityDefaultOpen(group: ToolActivity | ThoughtActivity, active: boolean, openTools: ReadonlySet<string>) {
  if (group.kind === "thoughts") return active;
  return group.tools.some(tool => openTools.has(tool.id));
}

export function projectAcp(updates: readonly string[], inlinePlan = false) {
  const items: AcpItem[] = [];
  let plan: { content: string; status: string }[] = [];
  for (const encoded of updates) {
    try {
      const u = JSON.parse(encoded) as AcpUpdate;
      if (!u || typeof u !== "object") continue;
      if (!inlinePlan && u.sessionUpdate === "plan" && Array.isArray(u.entries)) plan = u.entries.map((e) => ({ content: e.content ?? "", status: e.status ?? "pending" }));
      else applyAcpUpdate(items, u);
    } catch { /* An older or damaged optional display record must not lose the turn. */ }
  }
  return { items, plan };
}

/** A completed receipt may contain only tools, or only legacy stdout. */
export function hasTranscriptReply(updates: readonly string[], fallback: string) {
  return !!agentReplies(transcriptItems(updates, fallback)).latest;
}

/** Receipts can precede a legacy stdout reply, or duplicate that stdout. */
export function transcriptItems(updates: readonly string[], fallback: string): AcpItem[] {
  const { items } = projectAcp(updates, true);
  if (!fallback.trim()) return items;
  const title = browserCompletionTitle(fallback);
  for (const item of items) {
    if (item.who !== "agent" || !item.text.trim()) continue;
    const recorded = browserCompletionTitle(item.text);
    if (recorded === undefined || recorded === title) return items;
  }
  items.push({ who: "agent", text: fallback });
  return items;
}
