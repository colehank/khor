import { useEffect, useMemo, useRef, useState } from "react";
import { Archive, ChevronDown, ChevronRight, Folder, LockKeyhole, Search, Plus } from "lucide-react";
import type { DeviceRow, SessionRow } from "@/api";
import { MachineFace, SessionFace } from "@/components/SessionFace";
import { ScrollArea } from "@/components/ScrollArea";
import { PopupButton, type PopupChoice } from "@/components/ui/popup-button";
import { sessionCwdOnScreen } from "@/lib/session-cwd";
import { gui } from "@/gen/catalog";
import { cn } from "@/lib/utils";
import "@/styles/session-directory.css";

type Workspace = {
  key: string;
  name: string;
  cwd: string;
  machine: DeviceRow;
  rows: SessionRow[];
};

export type SessionDirectoryProps = {
  rows: SessionRow[];
  devices: readonly DeviceRow[];
  loading?: boolean;
  selected: string | null;
  onSelect: (row: SessionRow) => void;
  onNew: (at?: { machine: string; dir?: string }) => void;
  query?: string;
};

function workspaceOf(row: SessionRow, machine: DeviceRow): Workspace {
  const cwd = sessionCwdOnScreen(row) || row.place || "";
  const name = cwd.split(/[\\/]/).filter(Boolean).at(-1) || "未指定工作区";
  return { key: `${machine.id}\n${cwd}`, name, cwd, machine, rows: [] };
}

function stats(rows: SessionRow[]) {
  const agents = new Set(rows.map(row => row.category ?? row.kind).filter(Boolean));
  return `${rows.length} 个会话 · ${agents.size} 个智能体`;
}

function sessionStats(row: SessionRow) {
  const age = row.at_ms > 0 ? formatAge(Date.now() - row.at_ms) : "";
  return [age, row.unread > 0 ? `${row.unread} 条未读` : null].filter(Boolean).join(" · ");
}

function formatAge(ms: number) {
  if (ms < 60_000) return "刚刚";
  const minutes = Math.floor(ms / 60_000);
  if (minutes < 60) return `${minutes} 分钟前`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} 小时前`;
  return `${Math.floor(hours / 24)} 天前`;
}

function machineChoices(devices: readonly DeviceRow[]): PopupChoice[] {
  return devices.filter(device => device.hosts).map(device => ({
    value: device.id,
    label: device.shown,
    note: device.me ? "本机" : undefined,
    preview: <MachineFace face={device.face} system={device.vitals?.vitals.system} size="tab" />,
  }));
}

function SessionEntry({ row, selected, onSelect }: { row: SessionRow; selected: boolean; onSelect: (row: SessionRow) => void }) {
  const label = row.title.trim() || "未命名会话";
  const status = row.word === "busy" ? "工作中" : row.word === "failed" ? "失败" : row.imported ? "已导入" : "可导入";
  return (
    <button
      type="button"
      className={cn("session-directory-entry", selected && "is-selected")}
      data-session={row.id}
      aria-current={selected || undefined}
      title={`${label} · ${row.home}${row.place ? ` · ${row.place}` : ""}`}
      onClick={() => onSelect(row)}
    >
      <SessionFace face={row.face} word={row.word} kind={row.kind} category={row.category} size="row" />
      <span className="session-directory-entry-copy">
        <strong>{label}</strong>
        <small>{sessionStats(row) || status} · {status}</small>
        {row.last && <small className="session-directory-preview">{row.last.replace(/\s+/g, " ")}</small>}
      </span>
      {row.imported && <LockKeyhole size={13} aria-label="已导入" />}
    </button>
  );
}

export function SessionDirectory({ rows, devices, loading = false, selected, onSelect, onNew, query = "" }: SessionDirectoryProps) {
  const availableMachines = useMemo(() => devices.filter(device => device.hosts), [devices]);
  const [machineId, setMachineId] = useState(() => availableMachines.find(device => device.me)?.id ?? availableMachines[0]?.id ?? "");
  const [filter, setFilter] = useState(query);
  const [open, setOpen] = useState<Set<string>>(() => new Set());
  const [archives, setArchives] = useState<Set<string>>(() => new Set());
  const booted = useRef(false);
  const machine = availableMachines.find(device => device.id === machineId) ?? availableMachines[0] ?? null;
  const needle = filter.trim().toLowerCase();
  const scopedRows = useMemo(() => rows.filter(row => {
    if (!machine || row.home !== machine.name) return false;
    if (!needle) return true;
    return [row.title, row.last, row.place, row.home, row.category, row.kind, row.id].filter(Boolean).join(" ").toLowerCase().includes(needle);
  }), [rows, machine, needle]);
  const groups = useMemo(() => {
    const map = new Map<string, Workspace>();
    for (const row of scopedRows) {
      const group = workspaceOf(row, machine!);
      const current = map.get(group.key);
      if (current) current.rows.push(row);
      else map.set(group.key, group);
    }
    return Array.from(map.values()).sort((a, b) => a.name.localeCompare(b.name, "zh-Hans-CN"));
  }, [machine, scopedRows]);
  const choices = useMemo(() => machineChoices(availableMachines), [availableMachines]);

  useEffect(() => {
    if (booted.current || !groups[0]) return;
    booted.current = true;
    setOpen(new Set([groups[0].key]));
  }, [groups]);

  useEffect(() => setFilter(query), [query]);

  function chooseWorkspace(group: Workspace) {
    setOpen(previous => {
      const next = new Set(previous);
      if (next.has(group.key)) next.delete(group.key); else next.add(group.key);
      return next;
    });
  }

  return (
    <section className="session-directory" aria-label="会话目录">
      <header className="session-directory-toolbar">
        <PopupButton
          look="plain"
          label="机器"
          value={machine?.id ?? ""}
          choices={choices}
          className="session-directory-machine"
          onPick={id => { setMachineId(id); setOpen(new Set()); setArchives(new Set()); }}
        />
        <label className="session-directory-search">
          <Search size={15} aria-hidden="true" />
          <input aria-label="搜索会话" value={filter} placeholder="搜索会话" onChange={event => setFilter(event.target.value)} />
        </label>
        <button type="button" className="session-directory-action" aria-label={gui.new_session} onClick={() => onNew(machine ? { machine: machine.name } : undefined)}><Plus size={18} /></button>
      </header>
      <ScrollArea className="session-directory-scroll" viewportClassName="session-directory-viewport">
        {loading ? <div className="session-directory-empty">正在读取会话…</div> : !machine ? <div className="session-directory-empty">没有可用的机器</div> : !groups.length ? <div className="session-directory-empty">这台机器没有可显示的会话</div> : (
          <div className="session-directory-tree" role="tree" aria-label={`${machine.shown} 的工作区和会话`}>
            <div className="session-directory-root" role="treeitem" aria-level={1}>
              <ChevronDown size={14} aria-hidden="true" />
              <MachineFace face={machine.face} system={machine.vitals?.vitals.system} size="row" />
              <span><strong>{machine.shown}</strong><small>{groups.length} 个工作区 · {scopedRows.length} 个会话</small></span>
            </div>
            {groups.map(group => {
              const isOpen = open.has(group.key) || group.rows.some(row => row.id === selected);
              const recent = group.rows.filter(row => !row.stale).sort((a, b) => b.at_ms - a.at_ms);
              const archived = group.rows.filter(row => row.stale).sort((a, b) => b.at_ms - a.at_ms);
              const archiveOpen = archives.has(group.key);
              return <section className="session-directory-workspace" key={group.key}>
                <button type="button" className={cn("session-directory-workspace-row", isOpen && "is-open")} role="treeitem" aria-level={2} aria-expanded={isOpen} onClick={() => chooseWorkspace(group)}>
                  {isOpen ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
                  <span className="session-directory-folder"><Folder size={16} /></span>
                  <span className="session-directory-workspace-copy"><strong>{group.name}</strong><small title={group.cwd}>{group.cwd || "未指定目录"}</small></span>
                  <small className="session-directory-count">{stats(group.rows)}</small>
                </button>
                {isOpen && <div className="session-directory-sessions" role="group">
                  {recent.map(row => <SessionEntry key={row.id} row={row} selected={row.id === selected} onSelect={onSelect} />)}
                  {archived.length > 0 && <>
                    <button type="button" className="session-directory-archive" role="treeitem" aria-level={3} aria-expanded={archiveOpen} onClick={() => setArchives(previous => { const next = new Set(previous); next.has(group.key) ? next.delete(group.key) : next.add(group.key); return next; })}>
                      {archiveOpen ? <ChevronDown size={13} /> : <ChevronRight size={13} />}<Archive size={14} /><span>已归档</span><small>{archived.length} 个会话</small>
                    </button>
                    {archiveOpen && archived.map(row => <SessionEntry key={row.id} row={row} selected={row.id === selected} onSelect={onSelect} />)}
                  </>}
                </div>}
              </section>;
            })}
          </div>
        )}
      </ScrollArea>
    </section>
  );
}
