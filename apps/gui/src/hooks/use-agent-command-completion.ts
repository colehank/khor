import {useLayoutEffect, useRef, useState, type RefObject, type SyntheticEvent} from 'react';
import {completeAgentCommand, matchingAgentCommands, type AgentCommand} from '@/lib/agent-commands';

/** Selection and dismissal belong to this editor; the adapter owns the candidate names. */
export function useAgentCommandCompletion({scope, commands, text, onChange, input, enabled = true}: {
  scope: string; commands: AgentCommand[]; text: string; onChange: (text: string) => void;
  input: RefObject<HTMLTextAreaElement | null>; enabled?: boolean;
}) {
  type Selection = {scope: string; text: string; start: number; end: number};
  const [selection, setSelection] = useState<Selection | null>(null);
  const lastSelection = useRef<Selection | null>(null);
  const pendingSelection = useRef<Selection | null>(null);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const start = selection?.scope === scope && selection.text === text ? selection.start : text.length;
  const end = selection?.scope === scope && selection.text === text ? selection.end : start;
  const key = JSON.stringify([scope, text, start, end]);
  const choices = enabled && dismissed !== key ? matchingAgentCommands(commands, text, start, end) : [];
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
  const choose = (name: string) => {
    if (!choices.some(command => command.name === name)) return;
    const next = completeAgentCommand(text, name, start, end);
    if (!next) return;
    const selected = {scope, text: next.text, start: next.cursor, end: next.cursor};
    pendingSelection.current = selected;
    onChange(next.text);
    remember(selected);
  };
  return {choices, choose, track, dismiss: () => setDismissed(key)};
}
