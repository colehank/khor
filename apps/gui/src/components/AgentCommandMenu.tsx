import {useId, useLayoutEffect, useRef} from 'react';
import {MenuViewport} from '@/components/ui/menu-viewport';
import {GlassSurface} from '@/components/GlassSurface';
import {agentCommandText} from '@/lib/agent-commands';
import type {ComposerCompletion} from '@/hooks/use-agent-command-completion';
import type {FileMentionState} from '@/lib/file-mentions';
import {IconBack, IconChevronRight, IconFiles} from '@/components/icons';
import {FileKindIcon} from '@/components/FileKindIcon';
import {pathLeaf} from '@/lib/path-input';
import {gui} from '@/gen/catalog';
import {cn} from '@/lib/utils';

export function AgentCommandMenu({id:providedId,commands, files, pick, onPick, onEnter, onUp, canGoUp}: {id?:string;commands: ComposerCompletion[]; files?: FileMentionState | null; pick: number; onPick: (name: string) => void; onEnter?: (name: string) => void; onUp?: () => void; canGoUp?: boolean}) {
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
    {files && <div className="flex min-h-[var(--tree-row)] min-w-0 shrink-0 items-center gap-xxs px-in text-caption text-secondary-foreground">
      {canGoUp && onUp && <button type="button" tabIndex={-1} data-file-reference-up aria-label="返回上一级" title="返回上一级（Shift+Tab）"
        className="grid w-[var(--tree-row)] shrink-0 self-stretch place-items-center rounded-sm hover:bg-fill"
        onPointerDown={event=>event.preventDefault()} onMouseDown={event=>event.preventDefault()} onClick={onUp}>
        <span className="grid size-4 place-items-center [&>svg]:size-full"><IconBack/></span>
      </button>}
      <span className="min-w-0 truncate">{files.location}</span>
    </div>}
    {files && !commands.length && <p role="status" className="shrink-0 px-in py-in text-callout text-secondary-foreground">{files.status === 'error' ? files.error : files.status === 'loading' ? '正在读取文件…' : '没有匹配的文件或目录'}</p>}
    <MenuViewport active={selected}>{commands.map((command, index) => {
      const file = 'kind' in command && command.kind === 'file';
      const hint = 'input' in command ? command.input?.hint : undefined;
      if (file) return <div key={command.name} data-file-reference-row data-on={index === selected}
        className={cn('flex min-h-[var(--tree-row)] w-full items-center rounded-sm px-in text-callout', index === selected ? 'bg-fill-strong text-foreground' : 'hover:bg-fill', index !== selected && pathLeaf(command.name).startsWith('.') && 'text-muted-foreground')}>
        <button id={`${id}-${index}`} type="button" role="option" aria-selected={index === selected} aria-label={`${pathLeaf(command.name)}${command.dir ? '，目录' : ''}`} data-slash-item={command.name}
          tabIndex={-1} className="flex min-w-0 flex-1 items-center gap-in self-stretch text-left"
          onPointerDown={event=>event.preventDefault()} onMouseDown={event=>event.preventDefault()} onClick={()=>onPick(command.name)}>
          <span className="grid size-4 flex-none place-items-center [&>svg]:size-full">{command.dir ? <IconFiles/> : <FileKindIcon name={pathLeaf(command.name)}/>}</span>
          <span className="min-w-0 truncate">{pathLeaf(command.name)}</span>
        </button>
        {command.dir && onEnter && <button type="button" tabIndex={-1} data-file-reference-enter={command.name} aria-label={`进入 ${pathLeaf(command.name)}`} title="进入目录（Tab）"
          className="grid w-[var(--tree-row)] shrink-0 self-stretch place-items-center rounded-sm text-muted-foreground hover:text-foreground"
          onPointerDown={event=>event.preventDefault()} onMouseDown={event=>event.preventDefault()} onClick={()=>onEnter(command.name)}>
          <span className="grid size-4 place-items-center [&>svg]:size-full"><IconChevronRight/></span>
        </button>}
      </div>;
      return <button key={command.name} id={`${id}-${index}`} type="button" tabIndex={-1} role="option" aria-selected={index === selected} data-slash-item={command.name} data-on={index === selected}
        className={cn('flex min-h-touch w-full flex-col items-start justify-center rounded-sm px-in py-in text-left text-callout pointer-fine:min-h-ctl-md', index === selected ? 'bg-fill-strong text-foreground' : 'hover:bg-fill')}
        onPointerDown={event => event.preventDefault()} onMouseDown={event => event.preventDefault()} onClick={() => onPick(command.name)}>
          <span className="w-full truncate">{agentCommandText(command.name)}</span>
          {command.description && <span className={cn('w-full truncate text-caption', index !== selected && 'text-secondary-foreground')}>{command.description}</span>}
          {hint && <span className={cn('w-full truncate text-caption', index !== selected && 'text-secondary-foreground')}>{hint}</span>}
      </button>;
    })}</MenuViewport>
    {files?.more && <p className="shrink-0 px-in py-xxs text-caption text-secondary-foreground">继续输入路径筛选</p>}
  </GlassSurface>;
}
