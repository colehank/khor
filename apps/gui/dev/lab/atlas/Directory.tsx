import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Activity, Archive, ChevronDown, ChevronRight, FolderOpen, LockKeyhole, Sparkle } from 'lucide-react';
import { sessionMark } from '@/components/BrandIcons';
import { FaceMark } from '@/components/FaceMark';
import { workspaceKind } from '@/components/SessionFace';
import { ScrollArea } from '@/components/ScrollArea';
import { Button } from '@/components/ui/button';
import { agents, ageText, type Agent, type CatalogSession, type SessionKind, type Workspace } from './catalog';

export type Pane = 'folders' | 'sessions' | 'detail';

type DirectoryProps = {
  groups: Workspace[];
  group?: Workspace;
  selected: CatalogSession | null;
  pane: Pane;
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

function AgentTree({agent, sessions, selected, expanded, onToggle, onPick}: {
  agent: Agent;
  sessions: CatalogSession[];
  selected: CatalogSession | null;
  expanded: boolean;
  onToggle: () => void;
  onPick: (session: CatalogSession) => void;
}) {
  const archived = sessions.filter(session => session.archived);
  const recent = sessions.filter(session => !session.archived);
  return <div className="agent-tree-group">
    <button type="button" role="treeitem" aria-level={2} className="agent-tree-row" aria-expanded={expanded} onClick={onToggle}>
      {expanded ? <ChevronDown size={14}/> : <ChevronRight size={14}/>}<AgentIcon agent={agent}/>
      <span><strong>{agents[agent]}</strong><small>{sessions.length} 个会话</small></span>
    </button>
    {expanded && <div className="agent-tree-sessions">
      {recent.map(session => <SessionEntry key={session.id} session={session} selected={session === selected} onPick={onPick}/>)}
      {archived.length > 0 && <div className="archive-label"><Archive size={13}/>已归档 {archived.length}</div>}
      {archived.map(session => <SessionEntry key={session.id} session={session} selected={session === selected} onPick={onPick}/>)}
    </div>}
  </div>;
}

function WorkspaceTree({groups, group, selected, pane, onWorkspace, onPick}: Pick<DirectoryProps, 'groups' | 'group' | 'selected' | 'pane' | 'onWorkspace' | 'onPick'>) {
  const root = useRef<HTMLDivElement>(null);
  const initial = useMemo(() => new Set(group ? [group.key] : groups.slice(0, 1).map(item => item.key)), [group, groups]);
  const [expandedWorkspaces, setExpandedWorkspaces] = useState<Set<string>>(initial);
  const [expandedAgents, setExpandedAgents] = useState<Set<string>>(new Set());

  useLayoutEffect(() => {
    if (group && !expandedWorkspaces.has(group.key)) {
      setExpandedWorkspaces(previous => new Set(previous).add(group.key));
    }
  }, [group, expandedWorkspaces]);
  useLayoutEffect(() => {
    if (!selected) return;
    const agentKey = selected.workspace + '::' + selected.agent;
    setExpandedWorkspaces(previous => previous.has(selected.workspace) ? previous : new Set(previous).add(selected.workspace));
    setExpandedAgents(previous => previous.has(agentKey) ? previous : new Set(previous).add(agentKey));
  }, [selected]);
  useLayoutEffect(() => {
    root.current?.querySelector('[aria-current]')?.scrollIntoView({block: 'nearest'});
  }, [selected, pane, expandedWorkspaces, expandedAgents]);

  return <div ref={root} className="directory-tree-body" role="tree" aria-label="工作区与会话">
    {groups.map(item => {
      const unique = Array.from(new Set(item.sessions.map(session => session.agent)));
      const agentGroups = unique.map(agent => ({
        agent,
        sessions: item.sessions.filter(session => session.agent === agent).sort((a, b) => b.at - a.at),
      }));
      const open = expandedWorkspaces.has(item.key);
      const isCurrent = item.key === group?.key;
      const label = `${item.name} · ${item.sessions.length} 个会话 · ${unique.length} 个智能体`;
      return <section key={item.key} className="workspace-tree-group">
        <button type="button" role="treeitem" aria-level={1} className="workspace-label" title={item.machine.shown + ' · ' + item.cwd}
          onClick={() => { onWorkspace(item); setExpandedWorkspaces(previous => { const next = new Set(previous); next.has(item.key) ? next.delete(item.key) : next.add(item.key); return next; }); }}
          aria-expanded={open} aria-current={isCurrent || undefined} data-workspace={item.cwd} data-machine={item.machine.id}>
          {open ? <ChevronDown size={15}/> : <ChevronRight size={15}/>}<WorkspaceIcon machine={item.machine}/>
          <span className="workspace-copy"><strong>{item.name}</strong><small>{item.machine.shown} · {item.cwd}</small></span>
          <span className="workspace-metrics"><b>{item.sessions.length} 个会话</b><AgentStack sessions={item.sessions} label={label}/></span>
        </button>
        {open && <div className="workspace-agents-tree">
          {agentGroups.map(({agent, sessions}) => {
            const key = item.key + '::' + agent;
            return <AgentTree key={key} agent={agent} sessions={sessions} selected={selected}
              expanded={expandedAgents.has(key)} onToggle={() => setExpandedAgents(previous => { const next = new Set(previous); next.has(key) ? next.delete(key) : next.add(key); return next; })} onPick={onPick}/>;
          })}
        </div>}
      </section>;
    })}
  </div>;
}

function Details({selected, group, onImport, onOpen}: Pick<DirectoryProps, 'selected' | 'group' | 'onImport' | 'onOpen'>) {
  if (!selected) return <article className="atlas-detail atlas-detail-empty" aria-label="会话详情">
    <FolderOpen size={24}/>
    <strong>{group ? group.name : '选择一个会话'}</strong>
    <p>{group ? `${group.sessions.length} 个会话 · ${new Set(group.sessions.map(session => session.agent)).size} 个智能体` : '从左侧工作区中展开智能体，再选择会话'}</p>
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

export function Columns({groups, group, selected, pane, onWorkspace, onPick, onImport, onOpen}: DirectoryProps) {
  return <div className="directory-columns">
    <ScrollArea className="directory-tree" viewportClassName="directory-viewport">
      <div className="directory-column-heading"><strong>工作区</strong><small>{groups.length}</small></div>
      <WorkspaceTree groups={groups} group={group} selected={selected} pane={pane} onWorkspace={onWorkspace} onPick={onPick}/>
    </ScrollArea>
    <Details key={selected?.id ?? 'empty'} selected={selected} group={group} onImport={onImport} onOpen={onOpen}/>
  </div>;
}
