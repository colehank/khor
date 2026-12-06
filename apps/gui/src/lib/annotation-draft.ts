import {addDeviceComposerFiles} from '@/lib/composer-file-input';
import {composerFiles} from '@/lib/composer-files';
import {sessionDrafts,syncSessionDrafts} from '@/hooks/use-session-draft';
import type {AnnotationTarget} from '@/components/ImageAnnotationTarget';
import {annotationFile,saveImageAnnotation,type ImageAnnotation} from '@/lib/image-annotations';
/** Only stages a draft. Upload and AI submission remain owned by explicit Send. */
export async function stageImageAnnotation(target:AnnotationTarget,record:ImageAnnotation,pendingKey?:string){
 const file=await annotationFile(record),store=composerFiles(target.kind==='khor'?`khor:${target.id}`:target.id);
 // Persist and detach only after rendering the deliverable succeeds, before publishing its draft.
 await saveImageAnnotation(record,'handoff');
 const old=store.snapshot().find(item=>pendingKey?item.key===pendingKey:item.annotation===record.key);
 const added=addDeviceComposerFiles(store,[file]);
 store.patch(added[0].key,{annotation:record.key});
 if(old)store.remove(old.key);
 const note=record.note.trim();
 if(note){const key=`${target.kind}:${target.id}`,prior=sessionDrafts.get(key);if(!prior.endsWith(note))sessionDrafts.set(key,prior?`${prior}\n\n${note}`:note);syncSessionDrafts();}
}
