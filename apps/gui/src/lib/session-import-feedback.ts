import type {ImportRow} from '@/api';
import {gui} from '@/gen/catalog';
import {agentPresentation} from '@/lib/acp-session';

export function importHint(row:ImportRow,reason=row.reason){
  const name=agentPresentation(row.agent).name;
  switch(reason){
    case 'runtime_missing':return gui.import_missing_runtime(name);
    case 'directory_missing':return gui.import_directory_deleted(row.cwd);
    case 'directory_unavailable':return gui.import_directory_unavailable;
    case 'directory_unknown':return gui.import_directory_unknown;
    case 'auth_required':return gui.import_sign_in_hint(name);
    case 'identity_conflict':return gui.import_identity_conflict;
    case 'restore_unsupported':return gui.import_update_hint;
    case 'adapter_unavailable':return gui.import_adapter_unavailable;
    case 'stale':return gui.import_refresh_required;
    case 'running_elsewhere':
    case 'thread_active_writer':return gui.import_writer_hint;
    case 'already_managed':return gui.import_existing;
    case 'action_changed':return gui.import_source_changed;
    case 'owner_unknown':return gui.import_owner_unknown;
    default:return row.execution==='live'?gui.import_writer_hint:gui.import_restore_failed;
  }
}

export function importFailure(error:unknown,row?:ImportRow,fallback=gui.import_restore_failed){
  const message=String(error instanceof Error?error.message:error).trim();
  if(message==='Sign in to the agent on the execution machine and refresh'){
    return row?importHint(row,'auth_required'):gui.import_auth_required;
  }
  const code=/^Session import (?:is unavailable|refused): ([a-z_-]+)$/.exec(message)?.[1];
  if(code&&row)return importHint(row,code.replaceAll('-','_'));
  return message===gui.import_source_changed?message:fallback;
}
