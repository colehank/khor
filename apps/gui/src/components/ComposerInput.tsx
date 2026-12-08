import {useImperativeHandle,useLayoutEffect,useRef,useState,type ComponentProps,type Ref,type KeyboardEvent,type ClipboardEvent} from 'react';
import {Compartment,EditorState,Transaction} from '@codemirror/state';
import {Decoration,EditorView,WidgetType,keymap,placeholder} from '@codemirror/view';
import {history,historyKeymap,invertedEffects,isolateHistory,standardKeymap} from '@codemirror/commands';
import {composerReferences,setComposerReferences,referenceLabel,type ComposerReference} from '@/lib/composer-references';
import {includesAttachment,type Attachment} from '@/lib/term-attachments';
import type {PendingFile} from '@/lib/composer-files';
import {cn} from '@/lib/utils';

export type ComposerSelection={value:string;selectionStart:number;selectionEnd:number};
export type ComposerInputHandle=ComposerSelection&{
 readonly element:HTMLElement|null;
 focus:(options?:FocusOptions)=>void;
 setSelectionRange:(start:number,end:number)=>void;
 replaceText:(text:string,cursor:number)=>void;
 insertReference:(source:Attachment,from:number,to:number)=>void;
};
type Props=Omit<ComponentProps<'textarea'>,'ref'|'onChange'|'onSelect'|'onFocus'|'onBlur'|'onKeyDown'|'onPaste'|'value'>&{
 ref?:Ref<ComposerInputHandle>;value:string;files:readonly PendingFile[];
 onChange:(selection:ComposerSelection)=>void;onSelect:(selection:ComposerSelection)=>void;
 onReferencesChange:(references:readonly ComposerReference[])=>void;
 onPreview:(source:Attachment)=>void;onFocus:()=>void;onBlur:()=>void;
 onKeyDown:(event:KeyboardEvent<HTMLElement>)=>void;onPaste:(event:ClipboardEvent<HTMLElement>)=>void;
};
const referencesOf=(files:readonly PendingFile[],text:string):ComposerReference[]=>files.flatMap(file=>file.source?(file.mentions??[]).filter(range=>text.slice(range.from,range.to)===referenceLabel(file.source!)).map(range=>({...range,source:file.source!})):[]);

/** Ordinary drafts keep the native textarea. The first file reference enables
 * the existing text engine, whose ranges, deletion and history own the links. */
export function ComposerInput(props:Props){
 const latest=useRef(props);latest.current=props;
 const native=useRef<HTMLTextAreaElement>(null),host=useRef<HTMLDivElement>(null),view=useRef<EditorView|null>(null);
 const [rich,setRich]=useState(()=>referencesOf(props.files,props.value).length>0);
 const restoreSelection=useRef<{start:number;end:number;before:string;from:number;to:number}|null>(null);
 const readOnly=useRef(new Compartment()),attributes=useRef(new Compartment());
 const selection=():ComposerSelection=>{
  const editor=view.current,range=editor?.state.selection.main;
  return editor&&range?{value:editor.state.doc.toString(),selectionStart:range.from,selectionEnd:range.to}:
   {value:native.current?.value??latest.current.value,selectionStart:native.current?.selectionStart??latest.current.value.length,selectionEnd:native.current?.selectionEnd??latest.current.value.length};
 };
 class FileLink extends WidgetType{
  constructor(readonly source:Attachment){super();}
  eq(other:FileLink){return this.source.key===other.source.key&&this.source.name===other.source.name;}
  toDOM(){
   const button=document.createElement('button');button.type='button';button.tabIndex=-1;
   button.textContent=referenceLabel(this.source);button.title=this.source.path;
   button.setAttribute('aria-label',`预览 ${this.source.name}`);button.dataset.composerFileReference=this.source.key;
   button.className='max-w-full truncate align-baseline text-brand-strong underline underline-offset-2';
   button.addEventListener('pointerdown',event=>event.preventDefault());
   button.addEventListener('click',()=>latest.current.onPreview(this.source));
   return button;
  }
 }
 const contentAttributes=()=>{
  const result:Record<string,string>={role:'textbox','aria-multiline':'true','aria-readonly':String(!!latest.current.readOnly),autocapitalize:'off',autocorrect:'off',spellcheck:'false',enterkeyhint:latest.current.enterKeyHint??'send'};
  for(const [key,value]of Object.entries(latest.current))if((key.startsWith('aria-')||key.startsWith('data-')||key==='role')&&value!==undefined&&key!=='data-composer-text')result[key]=String(value);
  return EditorView.contentAttributes.of(result);
 };
 const makeState=(text:string,references:readonly ComposerReference[])=>EditorState.create({doc:text,extensions:[
  composerReferences.init(()=>references),history(),keymap.of([...historyKeymap,...standardKeymap]),EditorView.lineWrapping,
  invertedEffects.of(tr=>tr.docChanged||tr.effects.some(effect=>effect.is(setComposerReferences))?[setComposerReferences.of(tr.startState.field(composerReferences))]:[]),
  EditorView.decorations.compute([composerReferences],state=>Decoration.set(state.field(composerReferences).map(reference=>Decoration.replace({widget:new FileLink(reference.source)}).range(reference.from,reference.to)),true)),
  EditorView.atomicRanges.of(editor=>Decoration.set(editor.state.field(composerReferences).map(reference=>Decoration.mark({}).range(reference.from,reference.to)),true)),
  placeholder(latest.current.placeholder??''),readOnly.current.of(EditorState.readOnly.of(!!latest.current.readOnly)),attributes.current.of(contentAttributes()),
  EditorView.theme({'&':{fontSize:'inherit',backgroundColor:'transparent'},'&.cm-focused':{outline:'none'},'.cm-scroller':{fontFamily:'inherit',lineHeight:'inherit',overflow:'visible'},'.cm-content':{padding:'0',minHeight:'1lh',minWidth:'0',maxWidth:'100%',flexShrink:'1',overflowWrap:'anywhere'},'.cm-line':{padding:'0'},'.cm-placeholder':{color:'var(--muted-foreground)'}}),
  EditorView.updateListener.of(update=>{
   if(update.docChanged||update.startState.field(composerReferences)!==update.state.field(composerReferences)){
    latest.current.onReferencesChange(update.state.field(composerReferences));latest.current.onChange(selection());
   }else if(update.selectionSet)latest.current.onSelect(selection());
  }),
 ]});
 useImperativeHandle(props.ref,()=>({
  get element(){return view.current?.contentDOM??native.current;},
  get value(){return selection().value;},get selectionStart(){return selection().selectionStart;},get selectionEnd(){return selection().selectionEnd;},
  focus:options=>(view.current?.contentDOM??native.current)?.focus(options),
  setSelectionRange(start,end){
   if(!view.current){native.current?.setSelectionRange(start,end);return;}
   const editor=view.current,max=editor.state.doc.length;
   editor.dispatch({selection:{anchor:Math.min(start,max),head:Math.min(end,max)}});
  },
  replaceText(text,cursor){
   const editor=view.current;
   if(!editor){latest.current.onChange({value:text,selectionStart:cursor,selectionEnd:cursor});return;}
   const old=editor.state.doc.toString();let from=0,suffix=0;
   while(from<old.length&&from<text.length&&old[from]===text[from])from++;
   while(suffix<old.length-from&&suffix<text.length-from&&old[old.length-1-suffix]===text[text.length-1-suffix])suffix++;
   editor.dispatch({changes:{from,to:old.length-suffix,insert:text.slice(from,text.length-suffix)},selection:{anchor:cursor},annotations:isolateHistory.of('full')});
  },
  insertReference(source,from,to){
   const editor=view.current,text=selection().value,label=referenceLabel(source),suffix=text.slice(to),insert=label+(/^\s/u.test(suffix)?'':' ');
   if(!editor){
    const value=text.slice(0,from)+insert+suffix,cursor=from+insert.length;
    restoreSelection.current={start:cursor,end:cursor,before:text,from,to};setRich(true);
    latest.current.onReferencesChange([{from,to:from+label.length,source}]);
    latest.current.onChange({value,selectionStart:cursor,selectionEnd:cursor});return;
   }
   const removed=editor.state.field(composerReferences).filter(reference=>includesAttachment(source,reference.source)&&reference.source.key!==source.key);
   const changes=[...removed.map(reference=>({from:reference.from,to:reference.to,insert:''})),{from,to,insert}].sort((a,b)=>a.from-b.from);
   const provisional=editor.state.update({changes}),position=provisional.changes.mapPos(from,-1),cursor=position+insert.length;
   editor.dispatch({changes,selection:{anchor:cursor},effects:setComposerReferences.of([...provisional.state.field(composerReferences),{from:position,to:position+label.length,source}]),annotations:isolateHistory.of('full')});
   editor.focus();
  },
 }));
 useLayoutEffect(()=>{
  if(!rich||!host.current)return;
  const pending=restoreSelection.current;restoreSelection.current=null;
  const editor=new EditorView({state:makeState(pending?.before??latest.current.value,pending?[]:referencesOf(latest.current.files,latest.current.value)),parent:host.current});view.current=editor;
  if(pending){editor.dispatch({changes:{from:pending.from,to:pending.to,insert:latest.current.value.slice(pending.from,pending.start)},effects:setComposerReferences.of(referencesOf(latest.current.files,latest.current.value)),selection:{anchor:pending.start,head:pending.end},annotations:isolateHistory.of('full')});editor.focus();}
  return()=>{view.current=null;editor.destroy();};
 },[rich]);
 useLayoutEffect(()=>{
  const editor=view.current;if(!editor)return;
  if(editor.state.doc.toString()!==props.value){const references=referencesOf(props.files,props.value);editor.setState(makeState(props.value,references));latest.current.onReferencesChange(references);return;}
  const owned=new Set(props.files.filter(file=>file.mentions?.length).map(file=>file.source?.key));
  const removed=editor.state.field(composerReferences).filter(reference=>!owned.has(reference.source.key));
  if(removed.length){editor.dispatch({changes:removed.map(reference=>({from:reference.from,to:reference.to,insert:''})),annotations:isolateHistory.of('full')});return;}
  editor.dispatch({effects:[readOnly.current.reconfigure(EditorState.readOnly.of(!!props.readOnly)),attributes.current.reconfigure(contentAttributes())],annotations:Transaction.addToHistory.of(false)});
 });
 const {ref:_,files:__,onReferencesChange:___,onPreview:____,onChange,onSelect,onFocus,onBlur,onKeyDown,onPaste,value,className,...nativeProps}=props;
 if(!rich)return <textarea {...nativeProps} ref={native} value={value} className={cn('w-full',className)}
  onChange={event=>onChange({value:event.currentTarget.value,selectionStart:event.currentTarget.selectionStart,selectionEnd:event.currentTarget.selectionEnd})}
  onSelect={event=>onSelect({value:event.currentTarget.value,selectionStart:event.currentTarget.selectionStart,selectionEnd:event.currentTarget.selectionEnd})}
  onFocus={onFocus} onBlur={onBlur} onKeyDown={onKeyDown} onPaste={onPaste}/>;
 return <div ref={host} data-composer-text data-composer-editor className={cn('w-full',className)}
  onFocus={onFocus} onBlur={onBlur} onKeyDownCapture={onKeyDown} onPasteCapture={onPaste}/>;
}
