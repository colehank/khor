import type {ComponentProps,Ref,KeyboardEvent,ClipboardEvent} from 'react';
import {referenceLabel,type ComposerReference} from '@/lib/composer-references';
import type {Attachment} from '@/lib/term-attachments';
import type {PendingFile} from '@/lib/composer-files';

export type ComposerSelection={value:string;selectionStart:number;selectionEnd:number};
export type ComposerInputHandle=ComposerSelection&{
 readonly element:HTMLElement|null;
 focus:(options?:FocusOptions)=>void;
 setSelectionRange:(start:number,end:number)=>void;
 replaceText:(text:string,cursor:number)=>void;
 insertReference:(file:PendingFile,from:number,to:number)=>void;
 appendFiles:(files:readonly PendingFile[])=>void;
};
export type ComposerInputProps=Omit<ComponentProps<'textarea'>,'ref'|'onChange'|'onSelect'|'onFocus'|'onBlur'|'onKeyDown'|'onPaste'|'value'>&{
 ref?:Ref<ComposerInputHandle>;value:string;files:readonly PendingFile[];
 onChange:(selection:ComposerSelection)=>void;onSelect:(selection:ComposerSelection)=>void;
 onReferencesChange:(references:readonly ComposerReference[])=>void;
 onPreview:(source:Attachment)=>void;onFocus:()=>void;onBlur:()=>void;
 onKeyDown:(event:KeyboardEvent<HTMLElement>)=>void;onPaste:(event:ClipboardEvent<HTMLElement>)=>void;
};

export const referencesOf=(files:readonly PendingFile[],text:string):ComposerReference[]=>files.flatMap(file=>(file.mentions??[]).filter(range=>text.slice(range.from,range.to)===referenceLabel(file)).map(range=>({...range,file})));
