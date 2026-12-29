import {lazy,Suspense,useCallback,useEffect,useImperativeHandle,useRef,useState} from 'react';
import {referenceLabel,type ComposerReference} from '@/lib/composer-references';
import type {PendingFile} from '@/lib/composer-files';
import {cn} from '@/lib/utils';
import {referencesOf,type ComposerInputHandle,type ComposerInputProps} from './ComposerInputTypes';
export type {ComposerInputHandle,ComposerInputProps,ComposerSelection} from './ComposerInputTypes';

const RichComposerInput=lazy(()=>import('./ComposerInputRich'));

/** Ordinary drafts stay on a native textarea. CodeMirror is loaded only when
 * a file reference needs its richer editing semantics. */
export function ComposerInput(props:ComposerInputProps){
  const latest=useRef(props);latest.current=props;
  const native=useRef<HTMLTextAreaElement>(null);
  const rich=useRef<ComposerInputHandle|null>(null);
  const restore=useRef<{start:number;end:number}|null>(null);
  // React detaches the textarea ref before removing the focused node. Transfer
  // focus only if the user is still editing, never back from a different control.
  const resumeFocus=useRef(false);
  const bindNative=useCallback((node:HTMLTextAreaElement|null)=>{
    const previous=native.current;
    if(previous){
      resumeFocus.current=previous===previous.ownerDocument.activeElement;
      restore.current??={start:previous.selectionStart,end:previous.selectionEnd};
    }
    native.current=node;
    if(node){
      const pending=restore.current;
      if(pending)node.setSelectionRange(pending.start,pending.end);
      restore.current=null;
      if(resumeFocus.current)node.focus({preventScroll:true});
    }
  },[]);
  const [richMode,setRichMode]=useState(()=>referencesOf(props.files,props.value).length>0);
  useEffect(()=>{
    if(!richMode&&referencesOf(props.files,props.value).length)setRichMode(true);
  },[props.files,props.value,richMode]);
  const selection=()=>({
    value:native.current?.value??latest.current.value,
    selectionStart:native.current?.selectionStart??latest.current.value.length,
    selectionEnd:native.current?.selectionEnd??latest.current.value.length,
  });
  const insertReference=(file:PendingFile,from:number,to:number)=>{
    const current=selection(),label=referenceLabel(file),suffix=current.value.slice(to),insert=label+(/^\s/u.test(suffix)?'':' ');
    const value=current.value.slice(0,from)+insert+suffix,cursor=from+insert.length;
    restore.current={start:cursor,end:cursor};setRichMode(true);
    latest.current.onReferencesChange([{from,to:from+label.length,file}]);
    latest.current.onChange({value,selectionStart:cursor,selectionEnd:cursor});
  };
  const appendFiles=(files:readonly PendingFile[])=>{
    const current=selection(),added=files;if(!added.length)return;
    const from=current.selectionStart,to=current.selectionEnd,prefix=from>0&&!/\s/u.test(current.value[from-1])?' ':'';
    let insert=prefix;const references:ComposerReference[]=[];
    for(const file of added){const label=referenceLabel(file);references.push({file,from:from+insert.length,to:from+insert.length+label.length});insert+=label+' ';}
    const value=current.value.slice(0,from)+insert+current.value.slice(to),cursor=from+insert.length;
    restore.current={start:cursor,end:cursor};setRichMode(true);
    latest.current.onReferencesChange(references);
    latest.current.onChange({value,selectionStart:cursor,selectionEnd:cursor});
  };
  useImperativeHandle(props.ref,()=>({
    get element(){return rich.current?.element??native.current;},
    get value(){return rich.current?.value??selection().value;},
    get selectionStart(){return rich.current?.selectionStart??selection().selectionStart;},
    get selectionEnd(){return rich.current?.selectionEnd??selection().selectionEnd;},
    focus(options){(rich.current?.element??native.current)?.focus(options);},
    setSelectionRange(start,end){if(rich.current)rich.current.setSelectionRange(start,end);else native.current?.setSelectionRange(start,end);},
    replaceText(text,cursor){
      if(rich.current){rich.current.replaceText(text,cursor);return;}
      latest.current.onChange({value:text,selectionStart:cursor,selectionEnd:cursor});
    },
    insertReference(file,from,to){if(rich.current)rich.current.insertReference(file,from,to);else insertReference(file,from,to);},
    appendFiles(files){if(rich.current)rich.current.appendFiles(files);else appendFiles(files);},
  }),[]);
  const {ref:_,files:__,onReferencesChange:___,onPreview:____,onChange,onSelect,onFocus,onBlur,onKeyDown,onPaste,value,className,...nativeProps}=props;
  const nativeElement=<textarea {...nativeProps} ref={bindNative} value={value} className={cn('w-full caret-current',className)}
    onChange={event=>onChange({value:event.currentTarget.value,selectionStart:event.currentTarget.selectionStart,selectionEnd:event.currentTarget.selectionEnd})}
    onSelect={event=>onSelect({value:event.currentTarget.value,selectionStart:event.currentTarget.selectionStart,selectionEnd:event.currentTarget.selectionEnd})}
    onFocus={onFocus} onBlur={onBlur} onKeyDown={onKeyDown} onPaste={onPaste}/>;
  if(!richMode)return nativeElement;
  return <Suspense fallback={nativeElement}>
    <RichComposerInput {...props} ref={rich} onReady={()=>{
      const pending=restore.current;
      restore.current=null;
      if(pending)rich.current?.setSelectionRange(pending.start,pending.end);
      if(resumeFocus.current)rich.current?.focus({preventScroll:true});
    }}/>
  </Suspense>;
}
