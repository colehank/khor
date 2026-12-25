// ACP adapters for the official shadcn/ui AI Elements patterns.
// Presentation primitives are vendored in ui/ai. Provenance: third-party/shadcn-ui.
import { createContext, lazy, Suspense, useContext, useEffect, useRef, useState, type ReactNode, type ComponentType } from "react";
import { Markdown } from "@/components/Markdown";
import { CodeBlock, CodeBlockHeader, CodeBlockTitle, CodeBlockActions, CodeBlockCopyButton, CodeBlockContent } from "@/components/ui/ai/code-block";
import { Button } from "@/components/ui/ai/button";
import { Item, ItemMedia, ItemContent, ItemTitle, ItemDescription, ItemActions } from "@/components/ui/ai/item";
import { Trace, TraceCollapsible, TraceCollapsibleContent, TraceCollapsibleTrigger, TraceDescription, TraceIcon, TraceLine, TraceTitle } from "@/components/ui/ai/trace";
import { BrainIcon, ShrinkIcon, CircleCheckIcon, CircleDotIcon, CircleIcon, FilePenLineIcon, FileTextIcon, LoaderCircleIcon, RouteIcon, SearchIcon, TerminalIcon, WrenchIcon } from "./icons";
import { IconBrowser, IconHistory, IconShield } from "@/components/icons";
import { gui, one, speaking } from "@/gen/catalog";
import type { ToolGroup } from "@/gen/bindings/ToolGroup";
import { count, runtimeClock, stretch, word } from "@/words";
import {AgentResource} from "./resource";
import { toolInputText, type AcpItem, type AcpCompaction, type AcpTool, type ToolActivity } from "@/lib/acp-view";

const AgentDiff = lazy(() => import("./diff").then((module) => ({ default: module.AgentDiff })));
const AgentPatch = lazy(() => import("./diff").then((module) => ({ default: module.AgentPatch })));

export type AgentToolData = AcpTool;

export type AgentPlanEntry = { content: string; status: string };

export function running(status: string): boolean {
  return status === "in_progress" || status === "pending";
}

const InsideThought = createContext(false);

// Radix reads layout and animation styles even for hidden content. Keep the
// detail body unmounted until its first open, then retain it so Radix can
// finish later closing animations without repeating that hidden-layout work.
function useTraceExpansion(open: boolean) {
  const [prepared, setPrepared] = useState(open);
  if (open && !prepared) setPrepared(true);
  return { mount: prepared || open };
}

export function AgentReasoning({ text, isStreaming }: { text: string; isStreaming: boolean }) {
  const [open, setOpen] = useState<boolean>();
  const inline = useContext(InsideThought);
  if(!text.trim())return null;
  const body = <div data-activity-thought="activity" className="text-read">
    <Markdown text={text} copyCode={false} className="text-muted-foreground" />
  </div>;
  if (inline) return body;
  return <ThoughtDisclosure open={open ?? isStreaming} active={isStreaming} onOpenChange={setOpen}>{body}</ThoughtDisclosure>;
}

export function ThoughtDisclosure({open, active, onOpenChange, children}: {
  open: boolean; active: boolean; onOpenChange: (value: boolean) => void; children: ReactNode;
}) {
  const details = useTraceExpansion(open);
  return (
    <Trace data-chat-reasoning data-reasoning-kind="activity" data-chat-activity-kind="thoughts">
      <TraceCollapsible open={open} onOpenChange={onOpenChange}>
        <TraceCollapsibleTrigger data-reasoning-toggle>
          <TraceLine className="text-callout" status={active ? "running" : undefined}>
            <TraceIcon><BrainIcon /></TraceIcon>
            <TraceTitle>{gui.chat_reasoning}</TraceTitle>
          </TraceLine>
        </TraceCollapsibleTrigger>
        {details.mount && <TraceCollapsibleContent><InsideThought.Provider value>{children}</InsideThought.Provider></TraceCollapsibleContent>}
      </TraceCollapsible>
    </Trace>
  );
}

const toolIcons: Record<string, ComponentType<{className?: string}>> = {
  read: FileTextIcon, edit: FilePenLineIcon, search: SearchIcon, execute: TerminalIcon,
  fetch: IconBrowser, script: TerminalIcon, wait: IconHistory,
};

export function AgentBrowserCompletion({ title }: { title: string }) {
  return <Trace data-chat-browser-complete data-chat-activity-kind="browser" role="group" aria-label={gui.browser_tab}>
    <TraceLine className="text-callout">
      <TraceIcon><IconBrowser /></TraceIcon>
      <TraceTitle className="whitespace-normal" title={title}>{title}</TraceTitle>
    </TraceLine>
  </Trace>;
}

export function compactionLabel(status: string) {
  switch (status) {
    case 'in_progress': return gui.compaction_in_progress;
    case 'completed': return gui.compaction_completed;
    case 'cancelled': return gui.compaction_cancelled;
    case 'failed': return gui.compaction_failed;
    default: return gui.compaction_label;
  }
}

export function AgentCompaction({ item, onOpenFile }: { item: AcpCompaction; onOpenFile: (path: string) => void }) {
  const [open, setOpen] = useState(false);
  const details = useTraceExpansion(open);
  const more = item.summary.length > 0 || !!item.error;
  const line = <TraceLine className="text-callout" status={item.status === 'failed' ? 'error' : item.status === 'in_progress' ? 'running' : undefined}>
    <TraceIcon><ShrinkIcon /></TraceIcon>
    <TraceTitle>{compactionLabel(item.status)}</TraceTitle>
  </TraceLine>;
  return <Trace data-chat-compaction data-compaction-id={item.id} data-compaction-status={item.status} data-chat-activity-kind="compaction">
    {more ? <TraceCollapsible open={open} onOpenChange={setOpen}>
      <TraceCollapsibleTrigger>{line}</TraceCollapsibleTrigger>
      {details.mount && <TraceCollapsibleContent>
        {item.summary.map((part, index) => typeof part === 'string'
          ? <Markdown key={index} text={part} copyCode={false} />
          : <AgentResource key={index} item={part} onOpenFile={onOpenFile} />)}
        {item.error && <p role="alert" className="text-destructive">{item.error}</p>}
      </TraceCollapsibleContent>}
    </TraceCollapsible> : line}
  </Trace>;
}

function toolKind(tool: AgentToolData) {
  const action = tool.presentation?.action ?? tool.sourceTool?.summary.presentation?.action ?? tool.commandAction?.type;
  if (action === "read" || action === "imageView") return "read";
  if (action === "search" || action === "listFiles") return "search";
  if (action === "edit" || action === "execute") return action;
  // Older sources can supply the native name but only the generic ACP kind.
  if (tool.kind === "other") {
    switch (tool.name ?? tool.presentation?.name ?? tool.sourceTool?.summary.presentation?.name) {
      case "read": case "read_file": case "Read": case "view_image": return "read";
      case "write": case "write_file": case "edit": case "edit_file": case "Write": case "Edit": case "apply_patch": return "edit";
      case "glob": case "grep": case "web_search": case "Glob": case "Grep": case "WebSearch": return "search";
      case "bash": case "Bash": case "exec_command": return "execute";
      case "web_fetch": case "WebFetch": return "fetch";
      case "exec": case "functions.exec": case "js": return "script";
      case "wait": case "functions.wait": case "wait_agent": case "sleep": return "wait";
    }
  }
  return tool.kind;
}

// A Codex wrapper can report multiple web operations. Links and queries are
// useful labels, but a response-local reference only makes sense to the tool.
function webOperationTitle(operation: string) {
  if (operation.startsWith("web.search ")) return gui.search_open + operation.slice("web.search".length);
  if (operation === "web.search") return gui.search_open;
  if (operation === "web.run" || operation === "web.open") return gui.chat_tool_browse;
  if (!operation.startsWith("web.open ")) return operation;
  const target = operation.slice("web.open ".length).trim();
  return /^https?:\/\//i.test(target) ? `${gui.borrow_web} ${target}` : gui.chat_tool_browse;
}

// Preserve the provider's own description. Translate a bare protocol name
// only when it is the tool itself or a known operation in a script wrapper.
function toolTitle(name: string | undefined, title: string, kind: string) {
  const wrapper = name === "exec" || name === "functions.exec";
  if (title && title !== name && !wrapper) return title;
  const label = title || name;
  if (wrapper && kind === "execute" && label !== "exec_command" && label !== "write_stdin") return label;
  if (wrapper && label?.includes("web.")) return label.split(" · ").map(webOperationTitle).join(" · ");
  switch (label) {
    case "exec": case "functions.exec": return gui.chat_tool_script;
    case "js": return gui.chat_tool_js;
    case "wait": case "functions.wait": case "wait_agent": case "sleep": return gui.chat_tool_wait;
    case "exec_command": return gui.chat_tool_command;
    case "write_stdin": return gui.chat_tool_terminal;
    case "apply_patch": return gui.chat_tool_patch;
    case "view_image": return gui.chat_tool_image_view;
    case "clock": return gui.chat_tool_clock;
    case "web.search": return gui.search_open;
    case "web.open": case "web.run": return gui.chat_tool_browse;
    default: return label || gui.history_tool_calls;
  }
}

function toolPresentation(tool: AgentToolData) {
  const fact = tool.presentation ?? tool.sourceTool?.summary.presentation;
  const action = fact ? {type:fact.action,subject:fact.subject} : tool.commandAction;
  const kind = toolKind(tool);
  const done=tool.status==='completed';
  const labels:Record<string,string>={read:done?gui.chat_tool_read_done:gui.chat_tool_read,listFiles:gui.chat_tool_list_files,search:done?gui.chat_tool_search_done:gui.search_open,edit:done?gui.chat_tool_edit_done:gui.chat_tool_edit,imageView:gui.chat_tool_image_view,imageGeneration:gui.chat_tool_image_generation};
  const actionLabel=action&&labels[action.type];
  const title = actionLabel ? [actionLabel, action?.subject].filter(Boolean).join(" ") : toolTitle(tool.name ?? fact?.name, tool.title, kind);
  const Icon = kind === "fetch" ? IconBrowser : toolIcons[kind] ?? WrenchIcon;
  return { kind, title, Icon, hint:[title,tool.name??fact?.name].filter(Boolean).join(' · ') };
}

export function AgentTool({ tool, active = true, open, onOpenChange, onOpenFile,children }: {
  children?:ReactNode;
  tool: AgentToolData;
  active?: boolean;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onOpenFile: (path: string) => void;
}) {
  const diffs = tool.diffs ?? (tool.diff ? [tool.diff] : []), patches = tool.patches ?? [];
  const more = tool.where.length>0 || tool.deferred || children!==undefined || (tool.media?.length??0)>0 || diffs.length > 0 || patches.length > 0 || tool.out !== null || tool.raw !== null;
  const live = active && running(tool.status), failed = tool.status === "failed";
  const details = useTraceExpansion(open);
  const { kind, title, Icon, hint } = toolPresentation(tool);
  const line = <TraceLine status={live ? "running" : failed ? "error" : undefined}>
    <TraceIcon><Icon /></TraceIcon><TraceTitle title={hint}>{title}</TraceTitle>
    {live && <TraceIcon><LoaderCircleIcon className="motion-safe:animate-spin" /></TraceIcon>}
  </TraceLine>;
  const input = open && !diffs.length && !patches.length && tool.raw !== null ? toolInputText(tool.raw) : null;
  const wrote = tool.kind === "edit" && tool.status === "completed" ? [tool.diff?.path, ...tool.where].find((path): path is string => !!path && path.startsWith("/")) : null;
  return (
    <Trace data-chat-tool data-tool-id={tool.id} data-tool-status={tool.status} data-tool-kind={kind} data-tool-open={more ? (open ? "yes" : "no") : undefined}>
      {more ? <TraceCollapsible open={open} onOpenChange={onOpenChange}>
        <TraceCollapsibleTrigger data-tool-toggle title={title} aria-label={`${title} · ${live?"进行中":failed?"失败":tool.status==="completed"?"完成":"已停止"}`}>{line}</TraceCollapsibleTrigger>
        {details.mount && <TraceCollapsibleContent>
          {children??<div data-tool-body className="flex min-w-0 flex-col gap-row">
            {!diffs.length&&!patches.length&&tool.where.length>0&&<div className="flex min-w-0 flex-col gap-in">{tool.where.map(path=><button key={path} className="w-fit max-w-full break-all text-left text-caption underline underline-offset-2" onClick={()=>onOpenFile(path)}>{path}{(tool.locationLines??tool.presentation?.location_lines)?.[path] ? `:${(tool.locationLines??tool.presentation?.location_lines)![path]}` : ''}</button>)}</div>}
            {diffs.map((diff, i) => <Suspense key={`${diff.path}:${i}`} fallback={<div data-diff-loading className="h-16 rounded-md bg-muted" aria-hidden />}><AgentDiff diff={diff} wrote={tool.kind === "edit" && tool.status === "completed" && diff.path.startsWith("/") ? diff.path : wrote ?? null} onOpenFile={onOpenFile} /></Suspense>)}
            {patches.map((patch, i) => <Suspense key={`${patch.path}:${i}`} fallback={<div data-diff-loading className="h-16 rounded-md bg-muted" aria-hidden />}><AgentPatch path={patch.path} text={patch.text} onOpenFile={tool.status === "completed" && patch.path.startsWith("/") ? onOpenFile : undefined} /></Suspense>)}
            {diffs.length === 0 && patches.length === 0 && tool.raw !== null && <CodeBlock size="sm">
              <CodeBlockHeader><CodeBlockTitle>{input?.command ? gui.key_group_commands : gui.chat_tool_input}</CodeBlockTitle><CodeBlockActions><CodeBlockCopyButton value={input?.text ?? ''} aria-label={gui.copy_text} /></CodeBlockActions></CodeBlockHeader>
              <CodeBlockContent data-tool-raw className="max-h-64">{input?.text ?? ''}</CodeBlockContent>
            </CodeBlock>}
            {tool.media?.map((item,index)=><AgentResource key={index} item={item} onOpenFile={onOpenFile}/>)}
            {tool.out !== null && <CodeBlock size="sm" variant={failed ? "destructive" : "default"}>
              <CodeBlockHeader><CodeBlockTitle>{failed ? word("failed") : gui.usage_axis_output}</CodeBlockTitle><CodeBlockActions><CodeBlockCopyButton value={tool.out} aria-label={gui.copy_text} /></CodeBlockActions></CodeBlockHeader>
              <CodeBlockContent data-tool-out className="max-h-64">{tool.out}</CodeBlockContent>
            </CodeBlock>}
          </div>}
        </TraceCollapsibleContent>}
      </TraceCollapsible> : line}
    </Trace>
  );
}

function ToolCallCount({ count, previous }: { count: number; previous: number }) {
  const rolling = previous !== count;
  const [before, after] = (count === 1 ? one : gui).chat_activity_other(count).split(String(count));
  return <span className="inline-flex whitespace-pre">
    {before}
    <span className="relative block overflow-hidden text-center">
      <span key={count} data-chat-activity-count data-tool-count-enter={rolling ? "" : undefined} className="block">{count}</span>
      {rolling && <span key={`previous-${count}`} aria-hidden data-tool-count-exit className="absolute inset-0">{previous}</span>}
    </span>
    {after}
  </span>;
}

function ToolPreviewLine({ tool, active }: { tool: AgentToolData; active: boolean }) {
  const { title, Icon, hint } = toolPresentation(tool);
  const live = active && running(tool.status);
  return <>
    <TraceIcon><Icon /></TraceIcon>
    <TraceTitle title={hint}>{title}</TraceTitle>
    {live && <TraceIcon><LoaderCircleIcon className="motion-safe:animate-spin" /></TraceIcon>}
    {(live || tool.status === "failed") && <span className="sr-only"> · {word(live ? "busy" : "failed")}</span>}
  </>;
}

function completedActions(tools: readonly AcpTool[], pending: boolean) {
  const totals = new Map<string, number>();
  for (const tool of tools) {
    const kind = toolKind(tool);
    const category = tool.status === "failed" ? "failed" : Object.hasOwn(toolIcons, kind) ? kind : "other";
    totals.set(category, (totals.get(category) ?? 0) + 1);
  }
  return actionSummary(totals, pending);
}

function actionSummary(totals: ReadonlyMap<string, number>, pending = false) {
  const labels = Array.from(totals, ([kind, n]) => {
    // Until the directory is ready the page proves the actions, not their totals.
    if (pending) {
      switch (kind) {
        case "read": return gui.chat_tool_read;
        case "edit": return gui.chat_tool_edit;
        case "search": return gui.search_open;
        case "execute": return gui.key_group_commands;
        case "fetch": return gui.browser_tab;
        case "script": return gui.chat_tool_script;
        case "wait": return gui.chat_tool_wait;
        case "failed": return word("failed");
        default: return gui.history_tool_calls;
      }
    }
    const words = n === 1 ? one : gui;
    switch (kind) {
      case "read": return words.chat_activity_read(n);
      case "edit": return words.chat_activity_edit(n);
      case "search": return words.chat_activity_search(n);
      case "execute": return words.chat_activity_execute(n);
      case "fetch": return words.chat_activity_fetch(n);
      case "script": return words.chat_activity_script(n);
      case "wait": return words.chat_activity_wait(n);
      case "failed": return words.chat_activity_failed(n);
      default: return words.chat_activity_other(n);
    }
  });
  const first = totals.keys().next().value;
  return { title: labels.join(speaking() === "zh" ? "、" : ", "), Icon: toolIcons[first ?? ""] ?? WrenchIcon, failed: totals.has("failed") };
}

function indexedSummary(actions: ToolGroup['actions'], count: number | undefined) {
  if (!actions || !count) return;
  const totals = new Map<string, number>();
  let total = 0;
  for (const [kind, n] of Object.entries(actions)) {
    if (!Object.hasOwn(toolIcons, kind) && kind !== 'other' && kind !== 'failed') return;
    if (n === undefined || !Number.isSafeInteger(n) || n <= 0) return;
    total += n;
    totals.set(kind, n);
  }
  if (total === count) return actionSummary(totals);
}

export function AgentActivityDisclosure({ kind, activity, count, actionTotals, open, onOpenChange, children, latest, active, archived, completed=false, partial=false }: {
  kind: "tools" | "permissions";
  activity?: ToolActivity;
  count?: number;
  actionTotals?: ToolGroup['actions'];
  open: boolean;
  onOpenChange: (open: boolean) => void;
  children: ReactNode;
  latest?: AgentToolData;
  active: boolean;
  archived?: boolean;
  completed?: boolean;
  partial?: boolean;
}) {
  const tools = kind === "tools";
  const details = useTraceExpansion(open);
  const value=count??0;
  const [recent, setRecent] = useState<{ count: number; latest?: AgentToolData; previousCount: number; previousTool?: AgentToolData }>(
    { count:value, latest, previousCount:value },
  );
  if (value !== recent.count || latest !== recent.latest) {
    const added = tools && active && recent.count>0 && value > recent.count;
    setRecent({
      count:value, latest,
      previousCount: added ? recent.count : value === recent.count ? recent.previousCount : value,
      previousTool: added && latest?.id !== recent.latest?.id ? recent.latest
        : value === recent.count && latest?.id === recent.latest?.id ? recent.previousTool : undefined,
    });
  }
  if (tools && count === 1 && !archived && activity?.indices.length === 1) return children;

  const loaded = activity?.tools;
  const actions = (completed || !active) ? indexedSummary(actionTotals, count)
    ?? (loaded?.length && (partial || count === undefined || loaded.length === count)
      ? completedActions(loaded, count === undefined) : undefined)
    : undefined;
  const preview = open ? undefined : latest;
  const joining = active && recent.previousCount === 1 && value > 1;
  const Icon = tools ? IconHistory : IconShield;
  const previewLine = "flex min-w-0 items-center gap-in text-body transition-colors data-[tool-status=failed]:text-destructive motion-reduce:transition-none";
  return <Trace data-chat-activity-kind={kind} data-chat-activity-partial={partial?"true":"false"}>
    <TraceCollapsible open={open} onOpenChange={onOpenChange}>
      <TraceCollapsibleTrigger data-chat-older-tools={tools ? "" : undefined} data-tool-latest={latest?.id}
        data-chat-archived-tools={archived ? "" : undefined} data-chat-permissions-toggle={tools ? undefined : ""}>
        {actions ? <TraceLine className="text-callout" status={actions.failed ? "error" : undefined}>
          <TraceIcon><actions.Icon /></TraceIcon>
          <TraceTitle title={actions.title} className="whitespace-normal">{partial && `${gui.history_tools_loaded} · `}{actions.title}</TraceTitle>
        </TraceLine> :
        <TraceLine className="gap-0 text-callout">
          <span className="grid shrink-0 grid-cols-1" data-tool-group-enter={joining ? "" : undefined}>
            <span className="min-w-0 overflow-hidden">
              <span className={preview ? "me-in flex w-max items-center gap-2 border-e border-border pe-in" : "flex w-max items-center gap-2"}>
                <TraceIcon><Icon /></TraceIcon>
                <TraceTitle>{tools
                  ? count === undefined ? gui.history_tool_calls : <ToolCallCount count={count} previous={recent.previousCount} />
                  : gui.history_permission_activity}</TraceTitle>
                {!tools && count!==undefined&&<TraceDescription data-chat-activity-count="" className="rounded-full bg-fill px-in">
                  {count}
                </TraceDescription>}
              </span>
            </span>
          </span>
          {preview && <span data-chat-activity-preview={preview.id} data-tool-status={preview.status} className="relative min-w-0 overflow-hidden">
            <span key={preview.id} data-tool-preview-enter={recent.previousTool ? "" : undefined} data-tool-status={preview.status} className={previewLine}>
              <ToolPreviewLine tool={preview} active={active} />
            </span>
            {recent.previousTool && <span key={`previous-${preview.id}`} aria-hidden data-tool-preview-exit
              data-tool-status={recent.previousTool.status} className={`absolute inset-0 ${previewLine}`}>
              <ToolPreviewLine tool={recent.previousTool} active={false} />
            </span>}
          </span>}
        </TraceLine>}
      </TraceCollapsibleTrigger>
      {details.mount && <TraceCollapsibleContent className="flex flex-col gap-xxs">
        {children}
      </TraceCollapsibleContent>}
    </TraceCollapsible>
  </Trace>;
}

function elapsedTime(ms: number) {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  if (seconds < 60) return count.seconds(seconds);
  const minutes = stretch(Math.floor(seconds / 60) * 60_000);
  return seconds % 60 ? `${minutes} ${count.seconds(seconds % 60)}` : minutes;
}

function RuntimeElapsed({ startedAt, ticking }: { startedAt: number; ticking: boolean }) {
  const [firstSeen] = useState(Date.now);
  const [now, setNow] = useState(firstSeen);
  useEffect(() => {
    if (!ticking) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [ticking]);
  const elapsed = now - (startedAt > 0 ? startedAt : firstSeen);
  return <span aria-hidden className="shrink-0 whitespace-pre tabular-nums">{` (${runtimeClock(elapsed)})`}</span>;
}

function runtimeLabel(item?: AcpItem | null) {
  if (item?.who === "compaction") return compactionLabel(item.status);
  if (item?.who === "thought" && item.semantic === "reasoning_summary") return item.text.trim();
  if (item?.who === "plan") return item.entries.find(entry => entry.status === "in_progress")?.content;
  if (item?.who !== "tool" || !running(item.status)) return;
  // Keep exact command lines and paths in the tool details. A status can also
  // be announced by a screen reader, so use the public action, not raw input.
  const kind = toolKind(item);
  const verbs: Record<string, string> = {
    read: gui.chat_tool_read, edit: gui.chat_tool_edit, search: gui.search_open, execute: gui.chat_tool_run,
    script: gui.chat_tool_script, wait: gui.chat_tool_wait,
  };
  const verb = verbs[kind];
  if (!verb) return;
  const subject = (item.presentation ?? item.sourceTool?.summary.presentation ?? item.commandAction)?.subject;
  return subject ? `${verb} ${subject}` : `${verb}…`;
}

export function AgentRuntimeStatus({ item, startedAt, confirmation, ticking }: {
  item?: AcpItem | null; startedAt: number; confirmation?: boolean; ticking: boolean;
}) {
  const label = confirmation ? gui.chat_confirmation : runtimeLabel(item) || gui.chat_reasoning_active;
  return <div data-chat-runtime-status data-runtime-active={item?.who === 'compaction' && item.status !== 'in_progress' ? 'false' : 'true'} className="flex w-full min-w-0 items-center text-caption text-muted-foreground">
    {item?.who === 'compaction' && !confirmation
      ? <ShrinkIcon aria-hidden className={`me-in size-4 shrink-0 ${item.status === 'in_progress' ? 'motion-safe:animate-pulse' : ''}`} />
      : <span aria-hidden className="me-in size-1.5 shrink-0 rounded-full bg-foreground motion-safe:animate-pulse" />}
    <span data-runtime-label className="truncate" role="status">{label}</span>
    {(item?.who !== 'compaction' || item.status === 'in_progress') && <RuntimeElapsed startedAt={startedAt} ticking={ticking} />}
  </div>;
}

export function CompletedTurnActivity({ elapsed, open, onOpenChange, children }: {
  elapsed?: number; open: boolean; onOpenChange: (open: boolean) => void; children: ReactNode;
}) {
  const details = useTraceExpansion(open);
  return <Trace data-chat-completed-work>
    <TraceCollapsible open={open} onOpenChange={onOpenChange}>
      <TraceCollapsibleTrigger data-chat-completed-toggle>
        <TraceLine className="text-callout">
          <TraceTitle data-chat-completed-elapsed={elapsed === undefined ? undefined : ""}>
            {elapsed === undefined ? gui.chat_turn_view_process : gui.chat_turn_duration(elapsedTime(elapsed))}
          </TraceTitle>
        </TraceLine>
      </TraceCollapsibleTrigger>
      {details.mount && <TraceCollapsibleContent className="flex flex-col gap-xxs">{children}</TraceCollapsibleContent>}
    </TraceCollapsible>
  </Trace>;
}

export function AgentPlan({ entries }: { entries: AgentPlanEntry[] }) {
  if (entries.length === 0) return null;
  const live = entries.some((entry) => entry.status === "in_progress");
  const done = entries.filter((entry) => entry.status === "completed").length;
  return <Trace data-chat-plan>
    <TraceCollapsible defaultOpen>
      <TraceCollapsibleTrigger><TraceLine status={live ? "running" : undefined}>
        <TraceIcon><RouteIcon /></TraceIcon><TraceTitle>{gui.chat_plan}</TraceTitle><TraceDescription>{done}/{entries.length}</TraceDescription>
      </TraceLine></TraceCollapsibleTrigger>
      <TraceCollapsibleContent><Trace>
        {entries.map((entry, i) => <TraceLine key={i} data-plan-entry data-plan-status={entry.status} status={entry.status === "in_progress" ? "running" : entry.status === "pending" ? "pending" : undefined}>
          <TraceIcon>{entry.status === "completed" ? <CircleCheckIcon /> : entry.status === "in_progress" ? <CircleDotIcon /> : <CircleIcon />}</TraceIcon>
          <TraceTitle>{entry.content}</TraceTitle>
        </TraceLine>)}
      </Trace></TraceCollapsibleContent>
    </TraceCollapsible>
  </Trace>;
}

export function AgentConfirmation({ title, options, answer, canAnswer, onAnswer, embedded = false }: {
  title: string; options: [string, string][]; answer: string | null;
  canAnswer: boolean; onAnswer: (option: string) => Promise<unknown>; embedded?: boolean;
}) {
  const [pending, setPending] = useState<string | null>(null);
  const [submitted, setSubmitted] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const sending = useRef(false);
  const chosen = answer;
  if (chosen !== null) {
    const decision = options.find(([id]) => id === chosen)?.[1] ?? (chosen || gui.chat_request_closed);
    return <Trace data-chat-ask>
      <TraceCollapsible>
        <TraceCollapsibleTrigger title={title}><TraceLine>
          <TraceIcon><IconShield /></TraceIcon>
          <TraceTitle>{title}</TraceTitle>
          <TraceDescription data-ask-answer aria-live="polite" className="min-w-0 max-w-1/2 truncate">{decision}</TraceDescription>
        </TraceLine></TraceCollapsibleTrigger>
        <TraceCollapsibleContent><p>{title}</p><p>{decision}</p></TraceCollapsibleContent>
      </TraceCollapsible>
    </Trace>;
  }
  return <Item data-chat-ask data-ask-active aria-busy={pending !== null} variant={embedded ? "default" : "outline"} size="sm"
    className={embedded ? "flex-col items-stretch gap-in px-0 py-in" : undefined}>
    {!embedded && <ItemMedia variant="icon"><IconShield /></ItemMedia>}
    <ItemContent className="min-w-0">
      <ItemTitle>{gui.chat_confirmation}</ItemTitle>
      <ItemDescription className="line-clamp-none [overflow-wrap:anywhere]">{title}</ItemDescription>
      {pending !== null && <p data-ask-pending data-ask-phase={submitted ? "waiting" : "sending"} role="status" className="text-callout text-muted-foreground">{submitted ? gui.chat_confirmation_waiting : gui.chat_confirmation_sending}</p>}
      {error && <p role="alert" className="text-callout text-destructive">{error}</p>}
    </ItemContent>
    {canAnswer && <ItemActions className={embedded ? "flex-wrap justify-end" : "flex-wrap"}>
      {options.map(([id, label]) => <Button key={id} variant="outline" size="sm" disabled={pending !== null} loading={pending === id && !submitted} data-ask-option={id} data-ask-chosen={pending === id || undefined} onClick={async () => {
        if (sending.current) return;
        sending.current = true; setPending(id); setError(null);
        try { await onAnswer(id); setSubmitted(true); }
        catch (why) { sending.current = false; setPending(null); setSubmitted(false); setError(why instanceof Error ? why.message : String(why)); }
      }}>{label}</Button>)}
    </ItemActions>}
  </Item>;
}
