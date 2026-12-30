import type { ImportPreview } from '@/lib/session-import-preview';
import {EmptyState} from '@/components/RegionState';
import {ObservedSession,SessionPreviewLoading} from '@/views/DetailPane';

/** The sheet and the side panel share selection, loading and read-only content.
 * Keep an existing reader mounted while the same source refreshes. */
export function SessionImportReview({preview}:{preview:ImportPreview}){
  const {home,row,id,locator,issue,pending}=preview;
  if(issue&&!pending)return <EmptyState><span role="status">{issue}</span></EmptyState>;
  if(!locator||issue)return <SessionPreviewLoading/>;
  return <ObservedSession key={id} preview previewSource={{home,agent:row.agent,native:row.native_id}}
    row={{id,home,content_locator:locator,kind:'observe',category:row.agent,word:null,can_control:false}}/>;
}
