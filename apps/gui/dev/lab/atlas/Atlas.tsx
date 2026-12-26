import { useMemo, useState } from 'react';
import { createPortal } from 'react-dom';
import { Activity, ChevronLeft, FolderInput, LockKeyhole, Plus, Search, X } from 'lucide-react';
import { IconDevices, IconFiles } from '@/components/icons';
import { MachineFace } from '@/components/SessionFace';
import { importMachineAway } from '@/components/ImportPicker';
import { GlassCircle } from '@/components/Glass';
import { Button } from '@/components/ui/button';
import { PopupButton } from '@/components/ui/popup-button';
import type { AtlasProps, SessionSetupLab } from '../../../src/lib/session-setup-lab';
import { agents, ageText, directory, groupWorkspaces, type CatalogSession } from './catalog';
import { Columns, messageCountText, SessionIcon, WorkspaceIcon, type Pane } from './Directory';
import './atlas.css';
import './directory.css';

const filters = {all: '全部会话', recent: '未归档', archive: '已归档', imported: '已导入'};
type Filter = keyof typeof filters;

function SessionSearch({sessions, onPick, onClose, onClear}: {
  sessions: CatalogSession[];
  onPick: (session: CatalogSession) => void;
  onClose: () => void;
  onClear: () => void;
}) {
  const [query, setQuery] = useState('');
  const needle = query.trim().toLowerCase();
  const results = sessions.filter(session =>
    [session.title, session.machine.shown, session.cwd, agents[session.agent]].join(' ').toLowerCase().includes(needle));

  return <div className="atlas-shade" onClick={onClose}>
    <section role="search" onClick={event => event.stopPropagation()}>
      <div className="atlas-search">
        <Search size={18}/>
        <input aria-label="搜索会话、项目或智能体" autoFocus value={query} placeholder="搜索会话、项目或智能体"
          onChange={event => setQuery(event.target.value)}
          onKeyDown={event => {
            if (event.key === 'Enter' && !event.nativeEvent.isComposing && results[0]) onPick(results[0]);
          }}/>
        <Button variant="ghost" size="icon" aria-label="关闭搜索" onClick={onClose}><X size={18}/></Button>
      </div>
      <div className="atlas-results">
        {results.map(session => <button type="button" key={session.id} title={session.machine.shown + ' · ' + session.cwd} onClick={() => onPick(session)}>
          <SessionIcon agent={session.agent} kind={session.kind}/>
          <span>{session.title}<small>{session.machine.shown} · {session.project} · {ageText(session.days)}</small></span>
          {session.imported && <LockKeyhole aria-label="已导入" size={14}/>}
          {session.running && <Activity aria-label="其他宿主运行中" size={15}/>}
          <small className="atlas-search-stats">{messageCountText(session)}<br/>{session.mb} MB</small>
        </button>)}
        {!results.length && <button type="button" onClick={onClear}>没有匹配的会话，清除筛选</button>}
      </div>
    </section>
  </div>;
}

function Atlas({onNew, onOpen, onChange}: AtlasProps) {
  const [selected, setSelected] = useState<CatalogSession | null>(null);
  const [pane, setPane] = useState<Pane>('folders');
  const [machine, setMachine] = useState('');
  const [filter, setFilter] = useState<Filter>('all');
  const [project, setProject] = useState('');
  const [workspaceKey, setWorkspaceKey] = useState('');
  const [searching, setSearching] = useState(false);
  const [revision, setRevision] = useState(0);

  const {machines, sessions} = directory;
  const machineChoices = useMemo(() => [
    {value: '', label: '所有机器', preview: <IconDevices className="atlas-menu-icon"/>},
    ...machines.map(device => {
      const away = importMachineAway(device);
      return {
        value: device.id, label: device.shown, note: away ?? (device.me ? '本机' : undefined), disabled: !!away,
        preview: <MachineFace face={device.face} system={device.vitals?.vitals.system} size="tab"/>,
      };
    }),
  ], [machines]);
  const scope = useMemo(() => machine ? sessions.filter(session => session.machine.id === machine) : sessions,
    [machine, sessions]);
  const workspaces = useMemo(() => groupWorkspaces(scope), [scope]);
  const projectChoices = useMemo(() => [
    {value: '', short: '所有工作区', label: '所有工作区 · ' + workspaces.length, preview: <IconFiles className="atlas-menu-icon"/>},
    ...workspaces.map(group => ({
      value: group.key, label: group.name, note: machine ? group.cwd : group.machine.shown,
      preview: <WorkspaceIcon machine={group.machine} size="tab"/>,
    })),
  ], [workspaces, machine]);
  const byStatus = useMemo(() => {
    const all = project ? workspaces.find(item => item.key === project)?.sessions ?? [] : scope;
    return {
      all,
      recent: all.filter(session => !session.archived),
      archive: all.filter(session => session.archived),
      imported: all.filter(session => session.imported),
    };
  }, [scope, workspaces, project, revision]);
  const filterChoices = (Object.keys(filters) as Filter[]).map(value => ({
    value, short: filters[value], label: filters[value] + ' · ' + byStatus[value].length,
  }));
  const matches = byStatus[filter];
  const groups = useMemo(() => groupWorkspaces(matches), [matches]);
  const group = groups.find(item => item.key === workspaceKey) ?? groups[0];
  const current = selected && group?.sessions.includes(selected) ? selected : null;
  const filtersOn = !!(machine || project || filter !== 'all');

  function pickProject(key: string) {
    setProject(key);
    setWorkspaceKey(key);
    setSelected(null);
    setPane('folders');
  }
  function pickMachine(id: string) {
    setMachine(id);
    pickProject('');
  }
  function createSession() {
    if (group && (project || pane !== 'folders')) onNew({machine: group.machine.id, dir: group.cwd});
    else onNew(machine ? {machine} : undefined);
  }
  function showSession(session: CatalogSession) {
    setSearching(false);
    setSelected(session);
    setWorkspaceKey(session.workspace);
    setPane('detail');
  }
  function back() {
    if (pane === 'detail') setPane('sessions');
    else {
      setProject('');
      setWorkspaceKey('');
      setSelected(null);
      setPane('folders');
    }
  }
  function clear() {
    setSearching(false);
    pickMachine('');
    setFilter('all');
  }
  function toggleImport(session: CatalogSession) {
    if (session.running || importMachineAway(session.machine)) return;
    session.imported = !session.imported;
    onChange(session.imported ? undefined : session.id);
    if (filter === 'imported') setPane('sessions');
    setRevision(n => n + 1);
  }

  return <section className="atlas" aria-label="会话目录" data-pane={pane} onKeyDown={event => {
    if (event.key !== 'Escape' || event.nativeEvent.isComposing) return;
    event.stopPropagation();
    if (searching) setSearching(false);
    else back();
  }}>
    <header className="atlas-head">
      {pane !== 'folders' && <div className="atlas-title">
        <GlassCircle className="atlas-back"
          aria-label={pane === 'detail' ? '返回会话列表' : '返回工作区'} onClick={back}>
          <ChevronLeft size={20}/>
        </GlassCircle>
        {group && <div className="atlas-workspace-title">
          <h1>{group.name}</h1>
          <p title={group.cwd}>{!machine && <span>{group.machine.shown} ·</span>} {group.sessions.length} 个会话</p>
        </div>}
      </div>}
      <nav className="atlas-filters" aria-label="目录筛选">
        <PopupButton look="glass" label="机器" value={machine} choices={machineChoices}
          className="atlas-machine" onPick={pickMachine}/>
        <div className="atlas-scope">
          <PopupButton look="glass" label="工作区" value={project} choices={projectChoices}
            className="atlas-project" onPick={pickProject}/>
          <PopupButton look="glass" label="会话状态" value={filter} choices={filterChoices}
            className="atlas-status" onPick={value => {setFilter(value as Filter); if (pane === 'detail') setPane('sessions');}}/>
        </div>
      </nav>
      <div className="atlas-actions">
        {filtersOn && <Button variant="ghost" className="atlas-clear" onClick={clear}>重置</Button>}
        <GlassCircle aria-label="搜索会话" aria-expanded={searching} onClick={() => setSearching(true)}>
          <Search size={19}/>
        </GlassCircle>
        <GlassCircle aria-label="新建会话" onClick={createSession}><Plus size={20}/></GlassCircle>
      </div>
    </header>
    <span className="sr-only" aria-live="polite">{groups.length} 个工作区，{matches.length} 个会话</span>
    <div className="atlas-content">
      {groups.length ? <Columns groups={groups} group={group} selected={current} pane={pane}
        onWorkspace={item => {setWorkspaceKey(item.key); setSelected(null); setPane('folders');}}
        onPick={showSession} onImport={toggleImport} onOpen={onOpen}/>
        : <div className="atlas-empty">
          没有符合条件的会话
          <Button onClick={clear}>清除筛选</Button>
        </div>}
    </div>
    {searching && <SessionSearch sessions={matches} onPick={showSession}
      onClose={() => setSearching(false)} onClear={clear}/>}
  </section>;
}

const lab = {
  Atlas,
  importLabel: <><FolderInput size={17}/>导入会话</>,
  mark: {key: 'atlas', glyph: (className: string) => <FolderInput className={className}/>},
};
export function getSessionSetupLab(): SessionSetupLab | null {
  const start = document.documentElement.dataset.sessionSetup;
  if (start !== 'atlas' && start !== 'create') return null;
  // Preserve the selection and draft when narrow navigation replaces its detail subtree.
  const host = document.createElement('div');
  host.className = 'setup-host';
  return {
    ...lab, start,
    mount(slot) {
      if (slot) slot.appendChild(host);
      else host.remove();
    },
    render: tabs => createPortal(tabs, host),
  };
}
