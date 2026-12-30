import {useEffect, useId, useRef, useState, type KeyboardEvent} from 'react';
import {IconCheck, IconGear, IconPlus} from '@/components/icons';
import {Button} from '@/components/ui/button';
import {ComboboxField} from '@/components/ui/combobox';
import type {ChoiceOption} from '@/components/ui/choice-field';
import {Popover, PopoverAnchor, PopoverContent} from '@/components/ui/popover';
import {gui} from '@/gen/catalog';
import {imeKey} from '@/lib/ime';
import {groupLaunchChoices, type SessionLaunch} from '@/lib/new-session-choices';

type Option = ChoiceOption & {launch:SessionLaunch};
const mode=(option:Option)=>option.launch.kind==='shell'?'TUI':'GUI';

export function SessionLaunchPicker({choices,installed,recent,selected,disabled,launch,onPick,onPendingChange,onManage,onSave}:{
  choices:Option[];
  installed:readonly {id:string; registry:string|null}[];
  recent:string[];
  selected?:Option;
  disabled:boolean;
  launch:SessionLaunch;
  onPick:(launch:SessionLaunch,used?:boolean)=>void;
  onPendingChange:(pending:boolean)=>void;
  onManage?:()=>void;
  onSave?:()=>void;
}){
  const field=useRef<HTMLDivElement>(null);
  const input=useRef<HTMLTextAreaElement>(null);
  const menuId=useId();
  const [open,setOpen]=useState(false);
  const [draft,setDraft]=useState<string|null>(null);
  const [cursor,setCursor]=useState<string|null>(null);
  const {agents,commands}=groupLaunchChoices(choices,installed,recent,selected?.id);
  const manual=selected?.id==='command' && launch.kind==='shell';
  const label=manual?launch.command:selected?.label ?? (launch.kind==='agent'?launch.agent:launch.kind==='shell'?launch.command:'khor');
  // Keep the saved label out of the search text. WebKit can collapse a
  // programmatic selection at the end of an agent name after a tap.
  const text=draft??(open&&!manual?'':label);
  const placeholder=manual?gui.launch_command:(draft===null&&label)||gui.launch_input_hint;
  const term=draft?.trim().toLowerCase()??'';
  const matches=(option?:Option)=>option && [option.label,option.terms,option.aside,mode(option)]
    .some(value=>value?.toLowerCase().includes(term));
  const rows=agents.filter(row=>matches(row.gui)||matches(row.tui));
  const extras=commands.filter(matches);
  // Free text is a literal command, never an installed agent's executable path.
  const command=commands.find(item=>item.id==='command');
  if(term&&!manual&&!rows.length&&!extras.length&&command){
    extras.push({...command,label:text,launch:{kind:'shell',manual:true,command:text}});
  }
  const options=[...rows.map(row=>row.preferred),...extras];
  const visible=open&&options.length>0;
  const current=options.find(item=>item.id===cursor);
  const suggestion=current??(term&&!manual?options[0]:undefined);
  const preview=suggestion??selected;
  // A literal command stays literal until an agent or mode is explicitly picked.
  const pair=manual&&term&&!current?rows[0]:agents.find(row=>row.preferred.id===preview?.id);
  const optionId=(item:Option)=>menuId+'-'+item.id;
  const close=()=>{
    setOpen(false);
    setCursor(null);
    setDraft(null);
    onPendingChange(false);
  };
  useEffect(()=>()=>onPendingChange(false),[onPendingChange]);
  useEffect(()=>{
    if(cursor)document.getElementById(menuId+'-'+cursor)?.scrollIntoView({block:'nearest'});
  },[cursor,menuId]);
  const pick=(option:Option,focusCommand=true)=>{
    close();
    if(option.id!==selected?.id || option.id.startsWith('custom:'))onPick(option.launch,option.id!=='command');
    if(focusCommand&&option.id==='command')input.current?.focus({preventScroll:true});
  };
  const edit=(value:string)=>{
    setOpen(true);
    setDraft(value);
    setCursor(null);
    // Only explicit command editing writes through. A partial filter must
    // never overwrite the machine's saved choice or reset an agent's setup.
    if(manual)onPick({kind:'shell',manual:true,command:value},false);
    else onPendingChange(true);
  };
  const keyDown=(event:KeyboardEvent<HTMLTextAreaElement>)=>{
    if(imeKey(event))return;
    if(event.key==='Escape'&&open){
      event.preventDefault();
      event.stopPropagation();
      close();
    }else if(event.key==='ArrowUp'||event.key==='ArrowDown'){
      if(event.shiftKey||event.metaKey||event.ctrlKey||text.includes('\n')||!options.length)return;
      event.preventDefault();
      setOpen(true);
      const step=event.key==='ArrowDown'?1:-1;
      const index=suggestion?options.indexOf(suggestion):step>0?-1:0;
      setCursor(options[(index+step+options.length)%options.length]?.id??null);
    }else if(event.key==='Enter'&&!event.shiftKey){
      event.preventDefault();
      if(!open)setOpen(true);
      else if(suggestion)pick(suggestion);
      else close();
    }
  };
  const modeSwitch=(kind:'GUI'|'TUI',option?:Option)=>
    <button type="button" data-launch-switch={kind} disabled={disabled||!option}
      aria-pressed={!!preview&&mode(preview)===kind}
      onClick={()=>option&&pick(option)}>{kind}</button>;
  const modeButton=(option?:Option)=>{
    if(!option)return <span aria-hidden="true"/>;
    const active=selected?.id===option.id;
    return <button type="button" data-launch-mode data-choice-option={option.id} aria-pressed={active}
      aria-label={[option.label,option.aside,mode(option)].filter(Boolean).join(' ')} onClick={()=>pick(option)}>
      {active&&<IconCheck className="size-kind-mark"/>}{mode(option)}
    </button>;
  };
  return <>
    <Popover open={visible} onOpenChange={next=>{
      if(next)setOpen(true);
      else if(suggestion&&term&&!manual&&[suggestion.label,suggestion.terms].some(name=>name?.trim().toLowerCase()===term))pick(suggestion,false);
      else close();
    }}>
      <PopoverAnchor asChild>
        <div ref={field} data-launch-field>
          <ComboboxField ref={input} data-launch-trigger data-launch-command={manual||undefined}
            icon={preview?.icon}
            trailing={<span role="group" aria-label={gui.new_session_kind}>
              {modeSwitch('GUI',pair?.gui)}
              {modeSwitch('TUI',pair?.tui??(preview?.launch.kind==='shell'?preview:undefined))}
            </span>}
            role="combobox" aria-label={gui.launch_method} aria-haspopup="dialog" aria-expanded={visible}
            aria-controls={visible?menuId:undefined} aria-activedescendant={visible&&suggestion?optionId(suggestion):undefined}
            autoCapitalize="off" autoCorrect="off" spellCheck={false} autoComplete="off" disabled={disabled}
            placeholder={placeholder}
            value={text} onValueChange={edit} onKeyDown={keyDown}
            onFocus={event=>{if(!manual)event.currentTarget.select();}}
            onBlur={()=>{if(!visible&&draft!==null)close();}}
            onClick={()=>{
              if(manual){setDraft(null);setCursor(null);}
              setOpen(true);
            }}/>
        </div>
      </PopoverAnchor>
      <PopoverContent data-launch-popover id={menuId} align="start" aria-label={gui.launch_method} collisionPadding={12}
        onOpenAutoFocus={event=>event.preventDefault()}
        onCloseAutoFocus={event=>event.preventDefault()}
        onEscapeKeyDown={event=>{event.preventDefault();if(!imeKey(event))close();}}
        onInteractOutside={event=>{if(field.current?.contains(event.target as Node))event.preventDefault();}}>
        <div data-launch-options onMouseDown={event=>event.preventDefault()}>
          {rows.map(row=>{
            const item=row.gui??row.preferred;
            return <div key={item.id} data-launch-agent={item.id} data-current={preview?.id===row.preferred.id||undefined}>
              <button type="button" id={optionId(row.preferred)} data-launch-name
                aria-label={[item.label,item.aside,mode(row.preferred)].filter(Boolean).join(' · ')}
                title={item.label} onClick={()=>pick(row.preferred)}>
                {item.icon}
                <span className="min-w-0">{item.label}
                  {item.aside&&item.aside!==item.label&&<small className="block text-muted-foreground">{item.aside}</small>}
                </span>
              </button>
              {modeButton(row.gui)}{modeButton(row.tui)}
            </div>;
          })}
          {extras.length>0&&<div data-launch-commands>
            {extras.map(item=><button type="button" key={item.id} id={optionId(item)} data-choice-option={item.id}
              data-current={preview?.id===item.id||undefined} aria-pressed={selected?.id===item.id} onClick={()=>pick(item)}>
              {item.icon}<span className="min-w-0 flex-1 truncate">{item.label}</span>
              {item.id==='command'&&term&&<span className="text-callout text-muted-foreground">TUI</span>}
              {selected?.id===item.id&&<IconCheck className="size-kind-mark text-primary"/>}
            </button>)}
          </div>}
          {onManage&&<button type="button" data-launch-settings data-choice-option="manage" onClick={()=>{close();onManage();}}>
            <IconGear className="size-kind-mark"/>{gui.launch_manage}
          </button>}
        </div>
      </PopoverContent>
    </Popover>
    {manual&&<div className="mt-in flex min-w-0 flex-col gap-in">
      <span className="text-callout text-muted-foreground">{gui.launch_command_note}</span>
      {onSave&&launch.command.trim()&&<Button variant="ghost" className="self-start" onClick={()=>{close();onSave();}} disabled={disabled}>
        <IconPlus className="size-kind-mark"/>{gui.launch_add}
      </Button>}
    </div>}
  </>;
}
