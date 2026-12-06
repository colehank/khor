/** Original pixels and editable marks belong to a local document, never the source file.
 * This module has no marker.js runtime import: reading an image stays lightweight. */
import type {AnnotationState} from '@markerjs/markerjs3';
export type ImageAnnotation={key:string;source:string;rendered:string;state:AnnotationState;name:string;note:string;updated:number};
const DATABASE='khor.image-annotations.v1',STORE='images',WORKING='working';
const listeners=new Set<(key:string,sourceKey:string)=>void>();

/** A lookup hint for an unfinished source draft, not the annotation document's identity. */
export function imageAnnotationKey(source:string){
 let a=2166136261,b=5381;
 for(let i=0;i<source.length;i++){const c=source.charCodeAt(i);a=Math.imul(a^c,16777619);b=Math.imul(b,33)^c;}
 return `${source.length.toString(36)}-${(a>>>0).toString(36)}-${(b>>>0).toString(36)}`;
}
function open():Promise<IDBDatabase>{return new Promise((resolve,reject)=>{
 const request=indexedDB.open(DATABASE,2);let blocked=false;
 request.onupgradeneeded=()=>{
  const db=request.result;
  if(!db.objectStoreNames.contains(STORE))db.createObjectStore(STORE,{keyPath:'key'});
  // Version 1 documents remain addressable by their attachment key. Do not
  // associate already handed-off legacy annotations with their original again.
  if(!db.objectStoreNames.contains(WORKING))db.createObjectStore(WORKING);
 };
 request.onsuccess=()=>{const db=request.result;if(blocked){db.close();return;}db.onversionchange=()=>db.close();resolve(db);};
 request.onerror=()=>reject(request.error??Error('标注存储不可用'));
 request.onblocked=()=>{blocked=true;reject(Error('标注存储被其他窗口占用'));};
});}
export function watchImageAnnotation(source:string,ownedKey:string|undefined,refresh:()=>void){
 const sourceKey=imageAnnotationKey(source),listener=(key:string,changedSource:string)=>{if(ownedKey?key===ownedKey:changedSource===sourceKey)refresh();};
 listeners.add(listener);return()=>{listeners.delete(listener);};
}
export async function readImageAnnotation(source:string,ownedKey?:string|null):Promise<ImageAnnotation|null>{
 const db=await open();try{return await new Promise((resolve,reject)=>{
  const tx=db.transaction([STORE,WORKING],'readonly');let result:ImageAnnotation|null=null;
  const load=(key:string)=>{const request=tx.objectStore(STORE).get(key);request.onsuccess=()=>{const row=request.result as ImageAnnotation|undefined;result=row&&(ownedKey||row.source===source)?row:null;};};
  if(ownedKey)load(ownedKey);else{
   const request=tx.objectStore(WORKING).get(imageAnnotationKey(source));
   request.onsuccess=()=>{if(typeof request.result==='string')load(request.result);};
  }
  tx.oncomplete=()=>resolve(result);tx.onabort=()=>reject(tx.error??Error('标注读取失败'));tx.onerror=()=>{};
 });}finally{db.close();}
}
/** Only an unfinished source save is discoverable from the original. A handoff
 * removes that association, retaining the document for its output attachment. */
export async function saveImageAnnotation(record:ImageAnnotation,mode:'source'|'document'|'handoff'='source'):Promise<void>{
 const sourceKey=imageAnnotationKey(record.source),db=await open();try{await new Promise<void>((resolve,reject)=>{
  const tx=db.transaction([STORE,WORKING],'readwrite'),working=tx.objectStore(WORKING);tx.objectStore(STORE).put(record);
  if(mode==='source')working.put(record.key,sourceKey);
  if(mode==='handoff'){
   const current=working.get(sourceKey);
   current.onsuccess=()=>{if(current.result===record.key)working.delete(sourceKey);};
  }
  tx.oncomplete=()=>resolve();tx.onabort=()=>reject(tx.error??Error('标注未能保存'));tx.onerror=()=>{};
 });}finally{db.close();}
 for(const listener of listeners)listener(record.key,sourceKey);
}
export async function annotationFile(record:ImageAnnotation){
 const blob=await (await fetch(record.rendered)).blob();
 const stem=record.name.replace(/\.[^.]+$/,'')||'图片';
 return new File([blob],`${stem}-标注.png`,{type:'image/png'});
}
