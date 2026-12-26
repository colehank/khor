import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Activity, Archive, ChevronDown, ChevronRight, FolderOpen, LockKeyhole, Plus, Search, Sparkle } from 'lucide-react';
import type { DeviceRow } from '@/api';
import { sessionMark } from '@/components/BrandIcons';
import { FaceMark } from '@/components/FaceMark';
import { workspaceKind } from '@/components/SessionFace';
import { ScrollArea } from '@/components/ScrollArea';
import { Button } from '@/components/ui/button';
import { PopupButton, type PopupChoice } from '@/components/ui/popup-button';
import { GlassCircle } from '@/components/Glass';
import { agents, ageText, type Agent, type CatalogSession, type SessionKind, type Workspace } from './catalog';

export type Pane = 'folders' | 'sessions' | 'detail';

type DirectoryProps = {
  groups: Workspace[];
  group?: Workspace;
  machine?: DeviceRow;
  machineChoices: PopupChoice[];
  selected: CatalogSession | null;
  pane: Pane;
  onMachine: (id: string) => void;
  onSearch: () => void;
  onCreate: () => void;
  onWorkspace: (group: Workspace) => void;
  onPick: (session: CatalogSession) => void;
  onImport: (session: CatalogSession) => void;
  onOpen: (id: string) => void;
};

export function WorkspaceIcon({machine, size = 'row'}: {machine: Workspace['machine']; size?: 'row' | 'tab'}) {
  return <FaceMark className="atlas-workspace-icon" face={{machine: machine.face}} mark={workspaceKind(false)} size={size}/>;
}

export function AgentIcon({agent}: {agent: Agent}) {
  if (agent === 'gemini') return <Sparkle className="atlas-icon" fill="currentColor" aria-hidden/>;
  const Mark = sessionMark('agent', agent);
  return <Mark className="atlas-icon"/>;
}

export function SessionIcon({agent, kind = 'gui'}: {agent: Agent; kind?: SessionKind}) {
  const Mark = sessionMark(kind, agent);
  return <Mark className="atlas-icon"/>;
}

function sessionKindText(kind: SessionKind) {
  switch (kind) {
    case 'shell': return '终端';
    case 'tui': return 'TUI';
    case 'broadcast': return 'Khor';
    default: return 'GUI';
  }
}

function AgentStack({sessions, label}: {sessions: CatalogSession[]; label: string}) {
  const unique = Array.from(new Set(sessions.map(session => session.agent)));
  const visible = unique.slice(0, 4);
  return <span className="workspace-agents" aria-label={label} title={label}>
    <span className="workspace-agent-stack">
      {visible.map(agent => <AgentIcon key={agent} agent={agent}/>) }
    </span>
    <small>{unique.length} 个智能体</small>
  </span>;
}

export function messageCountText(session: CatalogSession) {
  // Each Lab turn has one prompt and one reply, regardless of chunk or tool count.
  return session.turnCount * 2 + ' 条消息';
}

function sessionStats(session: CatalogSession) {
  return messageCountText(session) + ' · ' + session.mb + ' MB';
}

function SessionEntry({session, selected, onPick}: {
  session: CatalogSession;
  selected: boolean;
  onPick: (session: CatalogSession) => void;
}) {
  const owned = session.imported;
  const agent = agents[session.agent];
  const state = session.running ? '其他宿主运行中' : owned ? '已导入' : '可导入';
  const hint = [session.title, session.machine.shown, session.cwd, agent, ageText(session.days), sessionStats(session), state];
  if (session.archived) hint.push('已归档');
  return <button type="button" role="treeitem" aria-level={3} className="directory-entry" data-session={session.id}
    title={hint.join(' · ')} aria-label={hint.join('，')} aria-current={selected || undefined}
    onClick={() => onPick(session)}>
    <SessionIcon agent={session.agent} kind={session.kind}/>
    <span>
      <span className="entry-name">{session.title}</span>
      <small>{ageText(session.days)} · {sessionStats(session)}</small>
    </span>
    {session.archived && <Archive size={13} aria-label="已归档"/>}
    {owned && <LockKeyhole size={13} aria-label="已导入"/>}
    {session.running && <Activity size={15} aria-label="其他宿主运行中"/>}
  </button>;
}

function keepSelectedInViewport(root: HTMLDivElement) {
  // Do not use Element.scrollIntoView here. It is allowed to move every
  // scrollable ancestor, which makes the whole Lab shell jump when a row is
  // selected. Move only Khor's own Glisse viewport instead.
  const target = root.querySelector<HTMLElement>('[data-session][aria-current]')
    ?? root.querySelector<HTMLElement>('[data-workspace][aria-current]');
  const viewport = root.closest<HTMLElement>('.directory-viewport');
  if (!target || !viewport) return;
  const view = viewport.getBoundingClientRect();
  const row = target.getBoundingClientRect();
  const inset = 6;
  if (row.top < view.top + inset) viewport.scrollTop -= view.top + inset - row.top;
  else if (row.bottom > view.bottom - inset) viewport.scrollTop += row.bottom - (view.bottom - inset);
}

function MachineTreeRow({machine, machineChoices, groups, sessionCount, onMachine, onSearch, onCreate}: Pick<DirectoryProps, 'machine' | 'machineChoices' | 'onMachine' | 'onSearch' | 'onCreate'> & {groups: Workspace[]; sessionCount: number}) {
  if (!machine) return null;
  return <div className="directory-machine-tree-row" role="treeitem" aria-level={1} aria-expanded="true" data-machine={machine.id}>
    <ChevronDown size={15} aria-hidden="true"/>
    <PopupButton look="plain" label="机器" value={machine.id} choices={machineChoices}
      className="directory-machine-selector" onPick={onMachine}/>
    <small>{groups.length} 个工作区 · {sessionCount} 个会话</small>
    <div className="directory-machine-actions">
      <GlassCircle aria-label="搜索会话" onClick={onSearch}><Search size={18}/></GlassCircle>
      <GlassCircle aria-label="新建会话" onClick={onCreate}><Plus size={19}/></GlassCircle>
    </div>
  </div>;
}

function WorkspaceTree({groups, group, machine, machineChoices, selected, pane, onMachine, onSearch, onCreate, onWorkspace, onPick}: Pick<DirectoryProps, 'groups' | 'group' | 'machine' | 'machineChoices' | 'selected' | 'pane' | 'onMachine' | 'onSearch' | 'onCreate' | 'onWorkspace' | 'onPick'>) {
  const root = useRef<HTMLDivElement>(null);
  const initial = useMemo(() => new Set(group ? [group.key] : groups.slice(0, 1).map(item => item.key)), [group, groups]);
  const [expandedWorkspaces, setExpandedWorkspaces] = useState<Set<string>>(initial);
  const [expandedArchives, setExpandedArchives] = useState<Set<string>>(new Set());

  useLayoutEffect(() => {
    if (!group) return;
    setExpandedWorkspaces(previous => previous.has(group.key) ? previous : new Set(previous).add(group.key));
  }, [group?.key]);
  useLayoutEffect(() => {
    if (!selected) return;
    setExpandedWorkspaces(previous => previous.has(selected.workspace) ? previous : new Set(previous).add(selected.workspace));
    if (selected.archived) setExpandedArchives(previous => previous.has(selected.workspace) ? previous : new Set(previous).add(selected.workspace));
  }, [selected]);
  useLayoutEffect(() => {
    if (root.current) keepSelectedInViewport(root.current);
  }, [selected, pane, expandedWorkspaces, expandedArchives]);

  const sessionCount = groups.reduce((count, item) => count + item.sessions.length, 0);
  return <div ref={root} className="directory-tree-body" role="tree" aria-label="机器、工作区与会话">
    <MachineTreeRow machine={machine} machineChoices={machineChoices} groups={groups} sessionCount={sessionCount}
      onMachine={onMachine} onSearch={onSearch} onCreate={onCreate}/>
    {groups.map(item => {
      const unique = Array.from(new Set(item.sessions.map(session => session.agent)));
      const recent = item.sessions.filter(session => !session.archived).sort((a, b) => b.at - a.at);
      const archived = item.sessions.filter(session => session.archived).sort((a, b) => b.at - a.at);
      const open = expandedWorkspaces.has(item.key);
      const archiveOpen = expandedArchives.has(item.key);
      const isCurrent = item.key === group?.key;
      const label = `${item.name} · ${item.sessions.length} 个会话 · ${unique.length} 个智能体`;
      return <section key={item.key} className="workspace-tree-group">
        <button type="button" role="treeitem" aria-level={2} className="workspace-label" title={item.machine.shown + ' · ' + item.cwd}
          onClick={() => { onWorkspace(item); setExpandedWorkspaces(previous => { const next = new Set(previous); next.has(item.key) ? next.delete(item.key) : next.add(item.key); return next; }); }}
          aria-expanded={open} aria-current={isCurrent || undefined} data-workspace={item.cwd} data-machine={item.machine.id}>
          {open ? <ChevronDown size={15}/> : <ChevronRight size={15}/>}<WorkspaceIcon machine={item.machine}/>
          <span className="workspace-copy"><strong>{item.name}</strong><small>{item.machine.shown} · {item.cwd}</small></span>
          <span className="workspace-metrics"><b>{item.sessions.length} 个会话</b><AgentStack sessions={item.sessions} label={label}/></span>
        </button>
        {open && <div className="workspace-sessions-tree">
          {recent.map(session => <SessionEntry key={session.id} session={session} selected={session === selected} onPick={onPick}/>)}
          {archived.length > 0 && <>
            <button type="button" role="treeitem" aria-level={3} className="archive-tree-row" aria-expanded={archiveOpen}
              onClick={() => setExpandedArchives(previous => { const next = new Set(previous); next.has(item.key) ? next.delete(item.key) : next.add(item.key); return next; })}>
              {archiveOpen ? <ChevronDown size={14}/> : <ChevronRight size={14}/>}<Archive size={14}/><span>已归档</span><small>{archived.length} 个会话</small>
            </button>
            {archiveOpen && <div className="archive-tree-sessions" role="group">
              {archived.map(session => <SessionEntry key={session.id} session={session} selected={session === selected} onPick={onPick}/>)}
            </div>}
          </>}
        </div>}
      </section>;
    })}
  </div>;
}

function Details({selected, group, onImport, onOpen}: Pick<DirectoryProps, 'selected' | 'group' | 'onImport' | 'onOpen'>) {
  if (!selected) return <article className="atlas-detail atlas-detail-empty" aria-label="会话详情">
    <FolderOpen size={24}/>
    <strong>{group ? group.name : '选择一个会话'}</strong>
    <p>{group ? `${group.sessions.length} 个会话 · ${new Set(group.sessions.map(session => session.agent)).size} 个智能体` : '从左侧打开工作区，再选择会话'}</p>
  </article>;
  const owned = selected.imported;
  return <article className="atlas-detail" aria-label="会话详情">
    <div className="atlas-row">
      <SessionIcon agent={selected.agent} kind={selected.kind}/>
      <span>{sessionKindText(selected.kind)} · {agents[selected.agent]} · {selected.archived ? '已归档' : '未归档'} · {sessionStats(selected)}</span>
    </div>
    <h2>{selected.title}</h2>
    <p>{selected.machine.shown} · {selected.cwd}<span> · {ageText(selected.days)}</span></p>
    <div className="atlas-excerpt"><p>{selected.prompt}</p><p>{selected.answer}</p></div>
    <div className="atlas-row atlas-buttons">
      {selected.running ? <span className="atlas-running"><Activity size={15}/>其他宿主运行中</span> : <>
        {owned && <Button onClick={() => onImport(selected)}>移出</Button>}
        <Button variant="primary" className="atlas-primary" onClick={() => owned ? onOpen(selected.id) : onImport(selected)}>
          {owned ? '打开会话' : '导入会话'}
        </Button>
      </>}
    </div>
  </article>;
}

export function Columns({groups, group, machine, machineChoices, selected, pane, onMachine, onSearch, onCreate, onWorkspace, onPick, onImport, onOpen}: DirectoryProps) {
  return <div className="directory-columns">
    <ScrollArea className="directory-tree" viewportClassName="directory-viewport">
      <WorkspaceTree groups={groups} group={group} machine={machine} machineChoices={machineChoices}
        selected={selected} pane={pane} onMachine={onMachine} onSearch={onSearch} onCreate={onCreate}
        onWorkspace={onWorkspace} onPick={onPick}/>
    </ScrollArea>
    <Details key={selected?.id ?? 'empty'} selected={selected} group={group} onImport={onImport} onOpen={onOpen}/>
  </div>;
}
