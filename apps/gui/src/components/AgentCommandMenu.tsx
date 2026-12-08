import {useId, useLayoutEffect, useRef} from 'react';
import {MenuViewport} from '@/components/ui/menu-viewport';
import {GlassSurface} from '@/components/GlassSurface';
import {agentCommandText} from '@/lib/agent-commands';
import type {ComposerCompletion} from '@/hooks/use-agent-command-completion';
import type {FileMentionState} from '@/lib/file-mentions';
import {IconFiles} from '@/components/icons';
import {FileKindIcon} from '@/components/FileKindIcon';
import {pathLeaf} from '@/lib/path-input';
import {gui} from '@/gen/catalog';
import {cn} from '@/lib/utils';

export function AgentCommandMenu({id:providedId,commands, files, pick, onPick}: {id?:string;commands: ComposerCompletion[]; files?: FileMentionState | null; pick: number; onPick: (name: string) => void}) {
  const fallbackId=useId(),id=providedId??fallbackId;
  const frame = useRef<HTMLDivElement>(null), open = commands.length > 0 || !!files;
  useLayoutEffect(() => {
    const menu = frame.current, anchor = menu?.parentElement;
    if (!open || !menu || !anchor) return;
    const fit = () => {
      const gap = parseFloat(getComputedStyle(menu).marginBottom) || 0;
      menu.style.maxHeight = Math.max(0, anchor.getBoundingClientRect().top - (window.visualViewport?.offsetTop ?? 0) - gap * 2) + 'px';
    };
    fit();
    const observer = new ResizeObserver(fit); observer.observe(anchor);
    window.addEventListener('resize', fit);window.visualViewport?.addEventListener('resize', fit);window.visualViewport?.addEventListener('scroll', fit);
    return () => {observer.disconnect();window.removeEventListener('resize', fit);window.visualViewport?.removeEventListener('resize', fit);window.visualViewport?.removeEventListener('scroll', fit);};
  }, [open]);
  if (!open) return null;
  const selected = Math.min(pick, commands.length - 1);
  return <GlassSurface ref={frame} id={id} data-slash-menu data-file-reference-menu={files ? '' : undefined} data-menu-frame role="listbox" aria-label={files ? '文件 · Khor' : gui.agent_commands} className="absolute bottom-full left-0 z-20 mb-in flex w-full flex-col overflow-hidden rounded-menu">
    {files && <div className="shrink-0 truncate px-in py-xxs text-caption text-secondary-foreground">{files.location}</div>}
    {files && !commands.length && <p role="status" className="shrink-0 px-in py-in text-callout text-secondary-foreground">{files.status === 'error' ? files.error : files.status === 'loading' ? '正在读取文件…' : '没有匹配的文件或目录'}</p>}
    <MenuViewport active={selected}>{commands.map((command, index) => {
      const file = 'kind' in command && command.kind === 'file';
      const hint = 'input' in command ? command.input?.hint : undefined;
      return <button key={command.name} id={`${id}-${index}`} type="button" role="option" aria-selected={index === selected} aria-label={file ? `${pathLeaf(command.name)}${command.dir ? '，目录' : ''}` : undefined} data-slash-item={command.name} data-on={index === selected} data-file-reference-row={file ? '' : undefined}
        className={cn('flex w-full rounded-sm px-in text-left text-callout', file
          ? 'min-h-[var(--tree-row)] items-center gap-in'
          : 'min-h-touch flex-col items-start justify-center py-in pointer-fine:min-h-ctl-md',
          index === selected ? 'bg-fill-strong text-foreground' : 'hover:bg-fill', file && index !== selected && pathLeaf(command.name).startsWith('.') && 'text-muted-foreground')}
        onPointerDown={event => event.preventDefault()} onMouseDown={event => event.preventDefault()} onClick={() => onPick(command.name)}>
        {file ? <>
          <span className="grid size-4 flex-none place-items-center [&>svg]:size-full">{command.dir ? <IconFiles/> : <FileKindIcon name={pathLeaf(command.name)}/>}</span>
          <span className="min-w-0 truncate">{pathLeaf(command.name)}</span>
        </> : <>
          <span className="w-full truncate">{agentCommandText(command.name)}</span>
          {command.description && <span className={cn('w-full truncate text-caption', index !== selected && 'text-secondary-foreground')}>{command.description}</span>}
          {hint && <span className={cn('w-full truncate text-caption', index !== selected && 'text-secondary-foreground')}>{hint}</span>}
        </>}
      </button>;
    })}</MenuViewport>
    {files?.more && <p className="shrink-0 px-in py-xxs text-caption text-secondary-foreground">继续输入路径筛选</p>}
  </GlassSurface>;
}
