"""Owned-window PNG publication barrier; never captures the system display."""
import json
import time

PNG_HEADER=b'\x89PNG\r\n\x1a\n'
PNG_END=b'\x00\x00\x00\x00IEND\xaeB`\x82'


def complete_png(path):
    try:
        with path.open('rb') as source:
            if source.read(8)!=PNG_HEADER:return False
            source.seek(-12,2)
            return source.read(12)==PNG_END
    except (OSError,ValueError):return False


def capture_ready(state, complete, epoch):
    workspace=state.get('workspace',{}) if isinstance(state,dict) else {}
    return (workspace.get('verified') is True and type(workspace.get('epoch')) is int and workspace.get('epoch')==epoch
            and workspace.get('rows')==['directory','file']
            and workspace.get('editor_active') is False and type(state.get('task_count')) is int and state.get('task_count')==1
            and state.get('image_ready') is True and type(state.get('glyph_pixels')) is int
            and state['glyph_pixels']>0 and complete)


def capture_diagnostic(state,image):
    state=state if isinstance(state,dict) else {}
    workspace=state.get('workspace',{})
    workspace=workspace if isinstance(workspace,dict) else {}
    parts=0;part_bytes=0;over_limit=False
    try:
        for part in image.parent.glob('.'+image.name+'.*.part'):
            parts+=1
            if parts>8:over_limit=True;break
            if not part.is_symlink():part_bytes+=part.stat().st_size
    except OSError:part_bytes=None
    return dict(image_ready=state.get('image_ready') is True,positive_glyphs=type(state.get('glyph_pixels')) is int
                and state['glyph_pixels']>0,png_complete=complete_png(image),
                part_count=min(parts,8),part_bytes=part_bytes,part_count_over_limit=over_limit,
                workspace_verified=workspace.get('verified') is True,
                editor_active=workspace.get('editor_active') is True,
                one_task=state.get('task_count')==1)


def wait_capture(report,child,image,deadline,epoch,*,clock=time.monotonic,pause=time.sleep):
    """Share the original editor deadline; no recapture, new command or retry."""
    latest=None
    while clock()<deadline:
        code=child.poll()
        if code is not None:
            raise AssertionError(dict(failure='desktop_exited_before_image',returncode=code,
                                      **capture_diagnostic(latest,image)))
        try:latest=json.loads(report.read_bytes())
        except (FileNotFoundError,json.JSONDecodeError):pass
        if isinstance(latest,dict):
            workspace=latest.get('workspace',{})
            if isinstance(workspace,dict) and workspace.get('epoch')!=epoch:
                raise AssertionError(dict(failure='workspace_epoch_changed_before_image',
                                          **capture_diagnostic(latest,image)))
            if capture_ready(latest,complete_png(image),epoch):
                if clock()>=deadline:break
                return latest
        pause(.05)
    raise TimeoutError(dict(failure='workspace_image_publication_deadline',
                            **capture_diagnostic(latest,image)))
