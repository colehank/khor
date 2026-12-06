/** Original pixels and editable marks belong to a local document, never the source file.
 * This module has no marker.js runtime import: reading an image stays lightweight. */
import type {AnnotationState} from '@markerjs/markerjs3';
export type ImageAnnotation={key:string;source:string;rendered:string;state:AnnotationState;name:string;note:string;updated:number};
const DATABASE='khor.image-annotations.v1',STORE='images';

/** A lookup hint, not a trust boundary. Exact original bytes are checked on read. */
export function imageAnnotationKey(source:string){
 let a=2166136261,b=5381;
 for(let i=0;i<source.length;i++){const c=source.charCodeAt(i);a=Math.imul(a^c,16777619);b=Math.imul(b,33)^c;}
 return `${source.length.toString(36)}-${(a>>>0).toString(36)}-${(b>>>0).toString(36)}`;
}
function open():Promise<IDBDatabase>{return new Promise((resolve,reject)=>{
 const request=indexedDB.open(DATABASE,1);let blocked=false;
 request.onupgradeneeded=()=>request.result.createObjectStore(STORE,{keyPath:'key'});
 request.onsuccess=()=>{const db=request.result;if(blocked){db.close();return;}db.onversionchange=()=>db.close();resolve(db);};
 request.onerror=()=>reject(request.error??Error('标注存储不可用'));
 request.onblocked=()=>{blocked=true;reject(Error('标注存储被其他窗口占用'));};
});}
export async function readImageAnnotation(source:string,ownedKey?:string|null):Promise<ImageAnnotation|null>{
 const db=await open();try{return await new Promise((resolve,reject)=>{
  const tx=db.transaction(STORE,'readonly'),request=tx.objectStore(STORE).get(ownedKey??imageAnnotationKey(source));
  let result:ImageAnnotation|null=null;
  request.onsuccess=()=>{const row=request.result as ImageAnnotation|undefined;result=row&&(ownedKey||row.source===source)?row:null;};
  tx.oncomplete=()=>resolve(result);tx.onabort=()=>reject(tx.error??Error('标注读取失败'));tx.onerror=()=>{};
 });}finally{db.close();}
}
export async function saveImageAnnotation(record:ImageAnnotation):Promise<void>{
 const db=await open();try{await new Promise<void>((resolve,reject)=>{
  const tx=db.transaction(STORE,'readwrite');tx.objectStore(STORE).put(record);
  tx.oncomplete=()=>resolve();tx.onabort=()=>reject(tx.error??Error('标注未能保存'));tx.onerror=()=>{};
 });}finally{db.close();}
}
export async function annotationFile(record:ImageAnnotation){
 const blob=await (await fetch(record.rendered)).blob();
 const stem=record.name.replace(/\.[^.]+$/,'')||'图片';
 return new File([blob],`${stem}-标注.png`,{type:'image/png'});
}
