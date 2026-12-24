import {messageAttachments,messageAttachmentText} from '@/lib/message-attachments';
import {UserChatMessage} from '@/views/UserChatMessage';
import {AgentResource} from './resource';
import {publicToolMedia} from '@/lib/chat-media';
import {speaking} from '@/gen/catalog';
import {MessageActions} from '@/components/MessageActions';
import { Fragment, memo, useMemo, useState, type ReactNode } from "react";
import { Message, MessageContent } from "@/components/ui/ai/message";
import { Markdown } from "@/components/Markdown";
import { activityDefaultOpen, agentReplies, browserCompletionTitle, completedTurnProcess, groupAgentActivity, pendingBrowserCompletion, transcriptBody, transcriptItems, turnElapsed, type AcpItem, type ToolActivity } from "@/lib/acp-view";
import { AgentActivityDisclosure, AgentBrowserCompletion, AgentCompaction, AgentPlan, AgentReasoning, AgentTool, CompletedTurnActivity, ThoughtDisclosure } from "./agent";

// Virtual row measurements can re-render the owner without changing any
// message. Catalog labels are global, so include the language explicitly.
const AgentMessage = memo(function AgentMessage({ text, compact, atMs, latestReply }: { language: string; text: string; compact: boolean; atMs?: number | null; latestReply?: boolean }) {
  if (!text.trim()) return null;
  const body = <Markdown text={text} className="text-read-ink" copyCode={!compact} />;
  return <Message role="article" aria-label="智能体" data-chat-message className={compact ? "text-read py-xxs" : "text-read py-row"}>
    <MessageContent>{compact ? body : <MessageActions text={text} atMs={atMs} latestReply={latestReply}>{body}</MessageActions>}</MessageContent>
  </Message>;
});

/** Identical content components for ACP-hosted agents and khor's ACP receipts. */
export function AgentContent({ item, streaming, finishedReply, active = true, open, onOpenChange, onOpenFile, atMs, latestReply }: {
  item: AcpItem; streaming: boolean; finishedReply: boolean; active?: boolean; latestReply?: boolean; open: boolean; atMs?: number | null;
  onOpenChange: (open: boolean) => void; onOpenFile: (path: string) => void;
}) {
  if(item.who==='user'||item.who==='resource'&&item.author==='user')return <UserChatMessage text={item.who==='user'?item.text:''} resources={item.who==='resource'?[item]:[]} machine="" shown="" atMs={atMs} onOpenFile={onOpenFile}/>;
  if(item.who==='plan')return <AgentPlan entries={item.entries}/>;
  if (item.who === 'compaction') return <AgentCompaction item={item} onOpenFile={onOpenFile} />;
  if(item.who==='resource')return <AgentResource item={item} onOpenFile={onOpenFile}/>;
  if (item.who === "thought") return item.semantic === "reasoning_summary" ? null : <AgentReasoning text={item.text} isStreaming={streaming} />;
  if (item.who === "tool") return <AgentTool tool={item} active={active} open={open} onOpenChange={onOpenChange} onOpenFile={onOpenFile} />;
  const browserTitle = browserCompletionTitle(item.text);
  if (browserTitle !== undefined) return <AgentBrowserCompletion title={browserTitle} />;
  if (streaming && pendingBrowserCompletion(item.text)) return null;
  return <AgentMessage language={speaking()} text={item.text} compact={!finishedReply} atMs={atMs} latestReply={latestReply} />;
}

export function CompletedTurnProcessItems({ items, renderItem, openTools, groupOpen, onGroupOpenChange,
  matchedIndex, onClearMatch,renderGroup }: {
  renderGroup?:(group:ToolActivity,open:boolean,onChange:(open:boolean)=>void)=>ReactNode;
  items: Parameters<typeof groupAgentActivity>[0];
  renderItem: (index: number) => ReactNode;
  openTools: ReadonlySet<string>;
  groupOpen: (toolId: string) => boolean | undefined;
  onGroupOpenChange: (toolId: string, open: boolean) => void;
  matchedIndex?: number;
  onClearMatch?: () => void;
}) {
  const { groups, owner } = groupAgentActivity(items);
  return items.map((item, index) => {
    if (item.who !== "tool" && item.who !== "thought") return renderItem(index);
    const group = groups.get(index);
    if (!group || group.kind === "permissions") return owner.has(index) ? null : renderItem(index);
    const matched = matchedIndex !== undefined && group.indices.includes(matchedIndex);
    const expanded = matched || (groupOpen(group.key) ?? activityDefaultOpen(group, false, openTools));
    const change = (next: boolean) => {
      if (matched && !next) onClearMatch?.();
      onGroupOpenChange(group.key, next);
    };
    if (group.kind === "thoughts") return <ThoughtDisclosure key={group.key} active={false} open={expanded} onOpenChange={change}>
      {expanded && group.indices.map(renderItem)}
    </ThoughtDisclosure>;
    const custom = renderGroup?.(group, expanded, change);
    if (custom !== undefined) return <Fragment key={group.key}>{custom}</Fragment>;
    return <AgentActivityDisclosure key={group.key} kind="tools" archived completed activity={group} count={group.tools.length}
      active={false} open={expanded} onOpenChange={change}>
      {expanded && group.indices.map(renderItem)}
    </AgentActivityDisclosure>;
  });
}

export function AgentTranscript({ updates, busy, fallback, onOpenFile, completed, startedAt, completedAt, durationMs, latestReply, separateReply = false }: {
  updates: readonly string[]; busy: boolean; fallback: string; completed?: boolean; startedAt?: number; completedAt?: number | null;
  durationMs?: number | null;
  latestReply?: boolean; separateReply?: boolean; onOpenFile: (path: string) => void;
}) {
  const source = useMemo(() => transcriptItems(updates, fallback), [updates, fallback]);
  const items = useMemo(() => transcriptBody(source), [source]);
  const attachments=useMemo(()=>messageAttachments(items),[items]);
  const activity = useMemo(() => groupAgentActivity(items), [items]);
  const {finished, latest} = useMemo(() => agentReplies(items, busy || separateReply), [items, busy, separateReply]);
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set());
  const [groupsOpen, setGroupsOpen] = useState<ReadonlyMap<string, boolean>>(new Map());
  const [workOpen, setWorkOpen] = useState<boolean>();
  // Completing a turn must not reparent the tool group the reader opened.
  // Explicitly opening an already archived process keeps that archive owner.
  const retainedTools = workOpen === undefined && [...activity.groups.values()].some(group =>
    group.kind !== "permissions" && (groupsOpen.has(group.key) || activityDefaultOpen(group, false, open)));
  const work = useMemo(() => {
    if (!completed || busy || retainedTools) return;
    const result = completedTurnProcess(items, separateReply);
    if (!result) return;
    const { indices } = result;
    return { indices, members: new Set(indices), items: indices.map(index => items[index]) };
  }, [items, completed, busy, retainedTools, separateReply]);
  const expandedWork = workOpen ?? open.size > 0;
  const renderItem = (item: AcpItem, index: number) => attachments.groups.has(index)?<UserChatMessage key={`user:${index}`} text={messageAttachmentText(items,attachments.groups.get(index)!)} resources={attachments.groups.get(index)!.resources} machine="" shown="" onOpenFile={onOpenFile}/>:<AgentContent
    key={item.who === "tool" ? `tool:${item.id}` : `${item.who}:${index}`} item={item}
    streaming={busy && item === source.at(-1)} finishedReply={!!completed && !busy && !separateReply && finished.has(item)} active={busy}
    atMs={item === latest ? completedAt : undefined} latestReply={latestReply && item === latest}
    open={item.who === "tool" && open.has(item.id)} onOpenFile={onOpenFile}
    onOpenChange={shown => {
      if (item.who !== "tool") return;
      setOpen(previous => {
        const next = new Set(previous);
        if (shown) next.add(item.id); else next.delete(item.id);
        return next;
      });
    }} />;
  const renderResults=(rows:readonly AcpItem[])=>rows.flatMap(item=>item.who==='tool'?publicToolMedia(item):[]).filter(media=>!items.some(item=>item.who==='resource'&&(media.uri&&media.uri===item.uri||media.data&&media.data===item.data))).map((media,index)=><AgentResource key={index} item={media} onOpenFile={onOpenFile}/>);
  return <>
    {items.map((item, index) => {
      const owner=attachments.owner.get(index);if(owner!==undefined&&owner!==index)return null;
      if (work?.members.has(index)) {
        if (index !== work.indices[0]) return null;
        return <Fragment key="completed-work"><CompletedTurnActivity elapsed={durationMs ?? turnElapsed(startedAt, completedAt)} open={expandedWork} onOpenChange={setWorkOpen}>
          <CompletedTurnProcessItems items={work.items} openTools={open}
            renderItem={offset => renderItem(work.items[offset], work.indices[offset])}
            groupOpen={toolId => groupsOpen.get(toolId)}
            onGroupOpenChange={(toolId, next) => setGroupsOpen(previous => new Map(previous).set(toolId, next))} />
        </CompletedTurnActivity>{renderResults(work.items)}</Fragment>;
      }
      const group = activity.groups.get(index);
      if (!group || group.kind === "permissions") return activity.owner.has(index) ? null : renderItem(item, index);
      const single = group.indices.length === 1;
      const active = busy && items[group.indices.at(-1)!] === source.at(-1);
      const expanded = groupsOpen.get(group.key) ?? activityDefaultOpen(group, active, open);
      const change = (next: boolean) => setGroupsOpen(previous => new Map(previous).set(group.key, next));
      if (group.kind === "thoughts") return <ThoughtDisclosure key={group.key} active={active} open={expanded} onOpenChange={change}>
        {expanded && group.indices.map(index => renderItem(items[index], index))}
      </ThoughtDisclosure>;
      return <div key={group.key} data-chat-activity={single ? undefined : ""}>
        <AgentActivityDisclosure kind="tools" activity={group} count={group.tools.length} open={expanded}
          latest={group.tools.at(-1)} active={active}
          onOpenChange={change}>
          {(single || expanded) && group.indices.map(index => renderItem(items[index], index))}
        </AgentActivityDisclosure>
        {renderResults(group.indices.map(index=>items[index]))}
      </div>;
    })}
  </>;
}
