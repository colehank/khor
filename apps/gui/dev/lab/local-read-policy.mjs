// Trusted server opt-in only: never accept a backend address from a Lab URL.
export const localReadCommands=[
 'devices','load','quota_board','usage','quota','about','road_share','subscription_candidates','preview_account',
 'agent_fleet','sessions','session_content','history_begin','history_page','history_projection',
 'history_activity','history_turns','history_seek','history_record','history_cancel',
];
export const localReadBlocked=['pin_device','forget_device','rename_device','set_watch','set_receive_dir','set_paused','set_machine_paused','set_avatar','set_label','set_seat','pin_account','rename_account','register_account','update_account','remove_account','import_subscription','open_session','open_shell','make_dir','save_launch_preset','delete_launch_preset','register_known_agent'];
export const localReadOnlyMessage='这是本机真实数据的只读预览，请在正式 App 中修改';

// Discovery and content bindings can change independently of the message
// timestamp. Each reader also needs its own one-shot history lease.
export const localReadVolatileCommands=new Set([
 'session_import','session_content','subscription_candidates','preview_account',
 'history_begin','history_page','history_projection','history_activity',
 'history_turns','history_seek','history_record','history_cancel',
]);

const sessionImportReadKinds=new Set(['read','inventory','refresh','preview']);

export function isLocalRead(command,body={}){
 if(localReadCommands.includes(command))return true;
 if(command==='session_import')return !!body&&typeof body==='object'&&!!body.action&&sessionImportReadKinds.has(body.action.kind);
 return command==='khor_agent'&&body.action==='read';
}
