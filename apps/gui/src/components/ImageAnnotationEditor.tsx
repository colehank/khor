import {useContext,useEffect,useRef,useState} from 'react';
import {AnnotationEditor} from '@markerjs/markerjs-ui';
import {Renderer,TextMarkerEditor,type MarkerArea} from '@markerjs/markerjs3';
import {Dialog,TaskOverlay,DialogHeader,DialogTitle,DialogBody,TaskActions,DialogContent,DialogFooter} from '@/components/ui/dialog';
import {Button} from '@/components/ui/button';
import {Textarea} from '@/components/ui/textarea';
import {Select} from '@/components/ui/select';
import {fetchSessions} from '@/api';
import {ImageAnnotationSource,useImageAnnotationTarget,annotationTarget,type AnnotationTarget} from '@/components/ImageAnnotationTarget';
import {saveImageAnnotation,type ImageAnnotation} from '@/lib/image-annotations';
import {saveResource} from '@/lib/resource-download';
import {stageImageAnnotation} from '@/lib/annotation-draft';
import {adaptMarkerEditor,commitMarkerEditor} from '@/lib/marker-editor-ui';
type SaveIntent='save'|'stage'|'download';
/** The complete upstream UI owns tools, icons and property panels; Khor owns the document and handoff. */
export default function ImageAnnotationEditor({source,name,existing,onClose,onSaved,onStaged}:{source:string;name:string;existing:ImageAnnotation|null;onClose:()=>void;onSaved:(record:ImageAnnotation)=>void;onStaged:(target:AnnotationTarget)=>void}){
 const [documentKey]=useState(()=>existing?.key??crypto.randomUUID());
 const home=useImageAnnotationTarget(),draftSource=useContext(ImageAnnotationSource),[target,setTarget]=useState<AnnotationTarget|null>(home),[choices,setChoices]=useState<AnnotationTarget[]>([]);
 const [host,setHost]=useState<HTMLDivElement|null>(null),areaRef=useRef<MarkerArea|null>(null),uiRef=useRef<AnnotationEditor|null>(null),baseline=useRef(''),baselineNote=useRef(existing?.note??'');
 const [note,setNote]=useState(existing?.note??''),[ready,setReady]=useState(false),[dirty,setDirty]=useState(false);
 const [busy,setBusy]=useState(false),[error,setError]=useState(''),[discard,setDiscard]=useState(false),[targetsError,setTargetsError]=useState(''),[targetAttempt,setTargetAttempt]=useState(0);
 const alive=useRef(true),lock=useRef(false),download=useRef<AbortController|null>(null),saved=useRef<ImageAnnotation|null>(null);
 const actions=useRef<{save:(intent:SaveIntent)=>Promise<void>;close:()=>void}>({save:async()=>{},close:()=>{}});
 useEffect(()=>{alive.current=true;return()=>{alive.current=false;download.current?.abort();};},[]);
 useEffect(()=>{if(home)return;let live=true;setTargetsError('');void fetchSessions('').then(rows=>{if(live)setChoices(rows.filter(row=>row.can_control&&!row.dead&&(row.kind==='gui'||row.kind==='broadcast')).map(annotationTarget));},()=>{if(live)setTargetsError('会话未能读取');});return()=>{live=false;};},[home,targetAttempt]);
 useEffect(()=>{
  if(!host)return;setReady(false);
  const ui=new AnnotationEditor(),img=new Image(),area=ui.markerArea;areaRef.current=area;uiRef.current=ui;
  ui.className='image-annotation-area';ui.setAttribute('aria-label','图片标注编辑器');
  // Keep upstream's export icon, but let the shared native/browser writer own saving and failures.
  ui.settings.renderOnSave=false;ui.settings.autoZoomIn=true;ui.settings.autoZoomOut=true;
  img.src=source;ui.targetImage=img;
  const update=()=>setDirty(JSON.stringify(area.getState())!==baseline.current);
  const show=()=>{if(existing)area.restoreState(existing.state,false);baseline.current=JSON.stringify(area.getState());setReady(true);update();};
  const exportImage=()=>void actions.current.save('download'),closeEditor=()=>actions.current.close();
  area.addEventListener('areashow',show);area.addEventListener('areastatechange',update);
  ui.addEventListener('editorsave',exportImage);ui.addEventListener('editorclose',closeEditor);
  // Stop at the native boundary, before Sheet's native pointer listener. React's delegated handler is too late.
  const ownGesture=(event:Event)=>event.stopPropagation();
  host.addEventListener('pointerdown',ownGesture);host.addEventListener('touchstart',ownGesture);
  img.onerror=()=>setError('图片未能打开');host.appendChild(ui);
  const detach=adaptMarkerEditor(ui);
  return()=>{detach();host.removeEventListener('pointerdown',ownGesture);host.removeEventListener('touchstart',ownGesture);area.removeEventListener('areashow',show);area.removeEventListener('areastatechange',update);ui.removeEventListener('editorsave',exportImage);ui.removeEventListener('editorclose',closeEditor);img.onerror=null;ui.remove();areaRef.current=null;uiRef.current=null;};
 },[host,source,existing]);
 // Retained session panes move their DOM host when hidden. Disconnect the SDK
 // before asking that owner to close: its connectedCallback rebuilds on a move.
 const release=()=>{uiRef.current?.remove();uiRef.current=null;areaRef.current=null;};
 const finish=()=>{release();if(saved.current)onSaved(saved.current);onClose();};
 const close=()=>{if(lock.current)return;if(dirty||note!==baselineNote.current)setDiscard(true);else finish();};
 const save=async(intent:SaveIntent)=>{
  const area=areaRef.current;if(!area||!ready||lock.current||intent==='stage'&&!target)return;
  lock.current=true;setBusy(true);setError('');
  try{
   if(uiRef.current)await commitMarkerEditor(uiRef.current);
   if(!alive.current)return;
   area.switchToSelectMode();
   const state=area.getState(),renderer=new Renderer();renderer.targetImage=area.targetImage;renderer.naturalSize=true;renderer.imageType='image/png';
   const rendered=await renderer.rasterize(state);
   const record:ImageAnnotation={key:documentKey,source,rendered,state,name,note,updated:Date.now()};
   await saveImageAnnotation(record,draftSource?.annotation?'document':'source');saved.current=record;baseline.current=JSON.stringify(state);baselineNote.current=note;
   if(alive.current)setDirty(false);
   if(intent==='stage'&&target)await stageImageAnnotation(target,record,home?.id===target.id&&home.kind===target.kind?draftSource?.pendingKey:undefined);
   if(intent==='download'){
    const controller=new AbortController();download.current=controller;
    try{await saveResource(rendered.slice(rendered.indexOf(',')+1),'image/png',controller.signal);}finally{download.current=null;}
   }
   if(!alive.current||intent==='download')return;
   release();
   onSaved(record);if(intent==='stage'&&target)onStaged(target);onClose();
  }catch(reason){if(alive.current)setError(`标注未能完成：${reason instanceof Error?reason.message:String(reason)}`);}
  finally{lock.current=false;if(alive.current)setBusy(false);}
 };
 actions.current={save,close};
 return <>
  <Dialog open onOpenChange={open=>{if(!open)close();}}><TaskOverlay data-image-annotation purpose="preview" initialHeight="large" maxHeight="large" className="image-annotation-dialog" onOpenAutoFocus={event=>{event.preventDefault();(event.target as HTMLElement).focus({preventScroll:true});}}>
   <DialogHeader><DialogTitle>标注 · {name}</DialogTitle></DialogHeader>
   <DialogBody className="image-annotation-body" onKeyDownCapture={event=>{
    const typing=event.nativeEvent.composedPath().some(node=>node instanceof Element&&node.matches('input,textarea,select,[contenteditable=true]'))||areaRef.current?.currentMarkerEditor?.is(TextMarkerEditor);
    if((event.metaKey||event.ctrlKey)&&event.key.toLowerCase()==='z'&&!typing){event.preventDefault();event.stopPropagation();if(event.shiftKey)areaRef.current?.redo();else areaRef.current?.undo();}
   }}>
    <div ref={setHost} data-annotation-canvas className="image-annotation-canvas" inert={!ready||busy} aria-busy={!ready||busy}/>
    <div className="flex flex-none flex-wrap items-center gap-in text-caption text-muted-foreground"><span>双指缩放、平移图片</span><a href="https://markerjs.com/" target="_blank" rel="noreferrer" className="ml-auto underline">marker.js</a></div>
    <label className="flex flex-none flex-col gap-in text-callout">说明（可选）<Textarea data-annotation-note rows={1} value={note} disabled={busy} onChange={event=>setNote(event.target.value)} placeholder="希望 AI 关注哪些地方"/></label>
    {!home&&<label className="flex flex-none items-center gap-in text-callout">加入会话<Select aria-label="接收标注的会话" value={target?.id??''} onValueChange={id=>setTarget(choices.find(choice=>choice.id===id)??null)} items={[{value:'',label:'选择会话'},...choices.map(choice=>({value:choice.id,label:choice.title}))]} disabled={busy}/></label>}
    {targetsError&&<p role="status" className="text-caption text-muted-foreground">{targetsError} <button className="underline" onClick={()=>setTargetAttempt(value=>value+1)}>重试</button></p>}
    {error&&<p role="alert" className="text-callout text-destructive">{error}</p>}
   </DialogBody>
   <TaskActions busy={busy} cancel={<Button onClick={close}>取消</Button>} primary={<Button data-annotation-stage disabled={!ready||!target} onClick={()=>void save('stage')}>加入草稿</Button>} tools={<><Button disabled={!ready||busy} onClick={()=>void save('save')}>保存标注</Button><span className="self-center text-caption text-muted-foreground">保存在这台设备，保留原图</span></>}/>
  </TaskOverlay></Dialog>
  <Dialog open={discard} onOpenChange={setDiscard}><DialogContent><DialogHeader><DialogTitle>放弃这次修改？</DialogTitle></DialogHeader><p>已保存的标注会保留</p><DialogFooter><Button onClick={()=>setDiscard(false)}>继续编辑</Button><Button variant="destructive" onClick={finish}>放弃修改</Button></DialogFooter></DialogContent></Dialog>
 </>;
}
