import {useLayoutEffect, useRef, useState, type RefObject, type SyntheticEvent} from 'react';
import {completeAgentCommand, matchingAgentCommands, type AgentCommand} from '@/lib/agent-commands';
import {browseFileMention, completeFileMention, fileMention, parentFileMention, type FileMentionChoice} from '@/lib/file-mentions';
import {includesAttachment, pathAttachment, type Attachment} from '@/lib/term-attachments';
import {useFileMention} from '@/hooks/use-file-mention';
import {directoryPrefix} from '@/lib/path-input';

export type ComposerCompletion = AgentCommand | FileMentionChoice;
type FileReferences = {machine: string; root: string; from: string | null; shown: string; selected: Attachment[]; onChoose: (entry: Attachment, replaced: Attachment[]) => void};

/** Selection and dismissal belong to this editor; the adapter owns the candidate names. */
export function useAgentCommandCompletion({scope, commands, text, onChange, input, enabled = true, references}: {
  scope: string; commands: AgentCommand[]; text: string; onChange: (text: string) => void;
  input: RefObject<HTMLTextAreaElement | null>; enabled?: boolean;
  /** Khor fallback only; a native adapter reference source must own @ first. */
  references?: FileReferences;
}) {
  type Selection = {scope: string; text: string; start: number; end: number};
  const [selection, setSelection] = useState<Selection | null>(null);
  const lastSelection = useRef<Selection | null>(null);
  const pendingSelection = useRef<Selection | null>(null);
  const [focused, setFocused] = useState(false);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const start = selection?.scope === scope && selection.text === text ? selection.start : text.length;
  const end = selection?.scope === scope && selection.text === text ? selection.end : start;
  const key = JSON.stringify([scope, text, start, end]);
  const available = enabled && focused && dismissed !== key;
  const mention = available && references ? fileMention(text, start, end) : null;
  const files = useFileMention(scope, references?.machine ?? '', references?.root ?? '', mention?.query ?? null);
  const choices: ComposerCompletion[] = mention ? files.choices : available ? matchingAgentCommands(commands, text, start, end) : [];
  const remember = (next: Selection) => {
    const last = lastSelection.current;
    if (last?.scope === next.scope && last.text === next.text && last.start === next.start && last.end === next.end) return false;
    lastSelection.current = next; setSelection(next); setDismissed(null); return true;
  };
  const track = (event: SyntheticEvent<HTMLTextAreaElement>) => {
    const field = event.currentTarget;
    return remember({scope, text: field.value, start: field.selectionStart, end: field.selectionEnd});
  };
  useLayoutEffect(() => {
    const next = pendingSelection.current, field = input.current;
    if (!next) return;
    if (next.scope !== scope) {pendingSelection.current = null;return;}
    if (!field || text !== next.text || field.value !== next.text) return;
    pendingSelection.current = null;
    field.focus({preventScroll: true});
    field.setSelectionRange(next.start, next.end);
  }, [scope, text, input, start, end]);
  const edit = (next: {text: string; cursor: number}) => {
    const selected = {scope, text: next.text, start: next.cursor, end: next.cursor};
    pendingSelection.current = selected;
    onChange(next.text);
    remember(selected);
  };
  const choose = (name: string) => {
    const choice = choices.find(command => command.name === name);
    if (!choice) return;
    const isFile = 'kind' in choice && choice.kind === 'file';
    const next = isFile ? completeFileMention(text, choice.label, start, end) : completeAgentCommand(text, name, start, end);
    if (!next) return;
    if (isFile && references) {
      const entry = pathAttachment(choice.name, references.from, references.shown, choice.dir, choice.dir ? null : choice.size);
      if (!references.selected.some(parent => parent.key === entry.key || includesAttachment(parent, entry))) references.onChoose(entry, references.selected.filter(child => includesAttachment(entry, child)));
    }
    edit(next);
  };
  const enter = (name: string) => {
    const choice = choices.find(choice => choice.name === name);
    if (!mention || !choice || !('kind' in choice) || !choice.dir) return false;
    const query = choice.label + directoryPrefix(choice.name).slice(choice.name.length);
    const next = browseFileMention(text, query, start, end);
    if (!next) return false;
    edit(next); return true;
  };
  const location = files.state?.status === 'ready' ? files.state.location : mention && !/[\\/]/.test(mention.query) ? references?.root || null : null;
  const parentQuery = mention ? parentFileMention(mention.query, location) : null;
  const up = () => {
    if (parentQuery === null) return false;
    const next = browseFileMention(text, parentQuery, start, end);
    if (!next) return false;
    edit(next); return true;
  };
  const tab = (name: string | undefined, backwards: boolean) => {
    if (!available) return false;
    if (backwards) return mention ? up() : false;
    if (!name || !choices.some(choice => choice.name === name)) return false;
    if (enter(name)) return true;
    choose(name); return true;
  };
  return {choices, files: mention ? files.state : null, open: choices.length > 0 || mention !== null, choose, track,
    enter, up, tab, canGoUp: parentQuery !== null,
    focus: () => setFocused(true), blur: () => setFocused(false), dismiss: () => setDismissed(key)};
}
