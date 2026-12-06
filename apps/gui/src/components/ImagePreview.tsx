/** Shared image reading surface. The annotation engine is loaded only on intent. */
import {lazy,Suspense,useContext,useEffect,useRef,useState} from 'react';
import {Toolbar} from 'glisse';
import {usePinch} from '@/hooks/use-pinch';
import {PreviewZoom} from '@/components/PreviewZoom';
import {ImageAnnotationSource} from '@/components/ImageAnnotationTarget';
import {readImageAnnotation,type ImageAnnotation} from '@/lib/image-annotations';
import {askOpenSession} from '@/lib/composer-handoff';
import './image-annotation.css';
const Editor=lazy(()=>import('@/components/ImageAnnotationEditor'));
export function ImagePreview({source,name,kind='image',onDone}:{source:string;name:string;kind?:string;onDone?:()=>void}){
 const ownedKey=useContext(ImageAnnotationSource)?.annotation;
 const [record,setRecord]=useState<ImageAnnotation|null>(null),[editing,setEditing]=useState(false),[original,setOriginal]=useState(false);
 const [loading,setLoading]=useState(true),[attempt,setAttempt]=useState(0);
 const [error,setError]=useState(''),[staged,setStaged]=useState<{id:string;title:string}|null>(null);
 const zoom=useRef<((factor:number)=>void)|null>(null),pinch=usePinch(zoom);
 useEffect(()=>{let live=true;setLoading(true);setRecord(null);setOriginal(false);setStaged(null);setError('');
  void readImageAnnotation(source,ownedKey).then(value=>{if(live){setRecord(value);setLoading(false);}},()=>{if(live){setError('已保存的标注未能读取');setLoading(false);}});
  return()=>{live=false;};
 },[source,ownedKey,attempt]);
 return <div data-image-preview className="flex min-h-0 min-w-0 flex-1 flex-col">
  <div className="flex flex-none flex-wrap items-center justify-between gap-in px-row py-in">
   <Toolbar aria-label="图片工具" items={[[{label:record?'继续标注':'标注',disabled:loading||!!error,onSelect:()=>setEditing(true)},...(record?[{label:original?'查看标注':'查看原图',onSelect:()=>setOriginal(!original)}]:[])]]}/>
   {staged&&<span role="status" className="text-caption text-muted-foreground">已加入“{staged.title}”草稿 <button className="underline" onClick={()=>{askOpenSession(staged.id);onDone?.();}}>查看草稿</button></span>}
   {error&&<span role="status" className="text-caption text-muted-foreground">{error} <button className="underline" onClick={()=>setAttempt(value=>value+1)}>重试</button></span>}
  </div>
  <div className="relative flex min-h-0 flex-1 items-center justify-center overflow-hidden p-row">
   <img key={original?'original':'marked'} ref={pinch} data-look={kind} src={record?(original?record.source:record.rendered):source} alt={name}
    className="max-h-full max-w-full object-contain data-[image-pan=ready]:cursor-grab data-[image-pan=dragging]:cursor-grabbing"/>
   <PreviewZoom onZoom={step=>zoom.current?.(step>0?1.25:.8)}/>
  </div>
  {editing&&<Suspense fallback={<div role="status" className="px-row py-in text-caption text-muted-foreground">加载中</div>}><Editor source={record?.source??source} name={record?.name??name} existing={record} onClose={()=>setEditing(false)}
   onSaved={value=>{setRecord(value);setOriginal(false);setError('');}} onStaged={target=>setStaged(target)}/></Suspense>}
 </div>;
}
