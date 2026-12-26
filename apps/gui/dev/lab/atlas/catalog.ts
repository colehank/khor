import type { DeviceRow } from '@/api';
import { importMachineAway } from '@/components/ImportPicker';
import { workspaceIdentity } from '@/views/workspace/workspace-memory';
import { labRoot } from '../world';

export const agents = {
  codex: 'Codex',
  claude: 'Claude',
  dsh: 'DeepSeek',
  gemini: 'Gemini',
};
export type Agent = keyof typeof agents;
export type SessionKind = 'gui' | 'tui' | 'shell' | 'broadcast';

const projects = [
  ['khor', '优化长会话滚动', '修复标签页恢复', '整理会话目录', '调整终端键盘'],
  ['schemamem', '记忆检索策略', '图模型评估', '分析召回率', '补齐基准测试'],
  ['ACL2027', '核对论文引用', '审阅实验章节', '准备匿名投稿', '汇总审稿意见'],
  ['Glisse', '玻璃材质调校', '控件动画曲线', '键盘焦点管理', '导出图标资源'],
  ['labsys', '整理实验日志', '检查数据管线', '任务队列监控', '汇总实验结果'],
  ['watta', '复核模型假设', '评估指标对比', '清理训练脚本', '更新项目说明'],
  ['HAD-MEEG', '绘制脑区分布图', '对齐时间序列', '分析采样窗口', '生成汇报图表'],
  ['khor-net', '中继链路测试', '断线恢复策略', '排查连接延迟', '跨设备同步'],
] as const;

function randomSource(seed: number) {
  return () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 4294967296;
  };
}

export type CatalogSession = {
  id: string;
  title: string;
  project: string;
  cwd: string;
  machine: DeviceRow;
  workspace: string;
  imported: boolean;
  agent: Agent;
  kind: SessionKind;
  archived: boolean;
  running: boolean;
  mb: number;
  turnCount: number;
  days: number;
  at: number;
  prompt: string;
  answer: string;
};

export function createCatalog(devices: DeviceRow[]) {
  const machines = devices.filter(device => device.hosts && !device.sponsor);
  const online = machines.filter(device => !importMachineAway(device));
  const sessions = online.length ? generateSessions(online) : [];
  for (const index of [0, 19, 62, 85, 115]) {
    if (sessions[index]) sessions[index].imported = true;
  }
  sessions.sort((a, b) => b.at - a.at);
  return {machines, sessions, agents};
}

// The atlas scene and its HTTP fixture share the same in-memory import state.
export let directory: ReturnType<typeof createCatalog>;
export function startCatalog(devices: DeviceRow[]) {
  directory = createCatalog(devices);
  return directory;
}

function generateSessions(machines: DeviceRow[]) {
  const random = randomSource(2718);
  const historyLength = randomSource(3141);
  const names = Object.keys(agents) as Agent[];
  const kinds: SessionKind[] = ['gui', 'gui', 'tui', 'shell', 'broadcast'];
  const now = Date.now();
  return projects.flatMap(([project, ...tasks], index) => {
    const count = 16 + (index * 5) % 9;
    const active = 9 + (index * 3) % 7;
    return Array.from({length: count}, (_, i): CatalogSession => {
      // The same project can have separate histories on several machines.
      const machine = machines[(project === 'khor' ? i : index) % machines.length];
      const cwd = labRoot(machine) + '/' + project;
      const task = tasks[i % tasks.length];
      const stage = ['方案', '实现', '复查', '测试', '回顾', '记录'][Math.floor(i / 4)];
      const archived = i >= active;
      const age = (i + random()) / active;
      const days = archived ? 24 + random() * 335 : Math.expm1(age * 4.6);
      return {
        id: 'gui/atlas-' + index + '-' + i,
        title: task + (i < 4 ? '' : ' · ' + stage),
        project, cwd, machine, archived, imported: false,
        workspace: workspaceIdentity({device: machine.id, path: cwd}),
        running: i === 0 && (index === 3 || index === 7),
        mb: Math.round((0.4 + Math.pow(random(), 2.3) * 63) * 10) / 10,
        turnCount: 1 + Math.floor(historyLength() ** 2 * 96),
        agent: names[Math.floor(random() * names.length)],
        kind: kinds[(i + index) % kinds.length],
        days, at: now - Math.round(days * 86400000),
        prompt: '帮我检查「' + task + '」的进展，整理一下下一步。',
        answer: '已核对 ' + project + ' 的' + stage + '。' + [
          '主要改动已经完成，还需要补一组边界条件。',
          '对比了两次运行的结果，差异集中在第一组样本。',
          '整理了复现步骤和修改记录，可以继续交叉检查。',
          '已把验证结果和待确认项汇总在项目目录里。',
        ][i % 4],
      };
    });
  });
}

export function groupWorkspaces(sessions: CatalogSession[]) {
  const groups = new Map<string, CatalogSession[]>();
  for (const session of sessions) {
    const group = groups.get(session.workspace);
    if (group) group.push(session);
    else groups.set(session.workspace, [session]);
  }
  return Array.from(groups, ([key, sessions]) => ({
    key, cwd: sessions[0].cwd, name: sessions[0].project, machine: sessions[0].machine, sessions,
  }));
}

export type Workspace = ReturnType<typeof groupWorkspaces>[number];

export function ageText(days: number) {
  if (days < 1 / 24) return Math.max(1, Math.floor(days * 1440)) + ' 分钟前';
  return days < 1 ? Math.floor(days * 24) + ' 小时前' : Math.floor(days) + ' 天前';
}
