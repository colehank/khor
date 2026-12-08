import type {DirListing} from '../gen/bindings/DirListing';
import {directoryPrefix, isWindowsPath} from './path-input';

export type FileMentionChoice = {kind: 'file'; name: string; label: string; description: string; dir: boolean; size: number};
export type FileMentionState = {location: string; status: 'loading' | 'ready' | 'error'; error?: string; more?: boolean};

/** Only an active, unselected @ word is a query. A literal/email is untouched. */
export function fileMention(text: string, start = text.length, end = start) {
  if (start !== end || start < 0 || start > text.length) return null;
  const match = /(?:^|\s)@(?:"([^"]*)|([^\s"]*))$/u.exec(text.slice(0, start));
  if (!match) return null;
  const quoted = match[1] !== undefined, query = match[1] ?? match[2];
  const from = start - query.length - (quoted ? 2 : 1);
  const closing = quoted ? text.indexOf('"', start) : -1;
  const to = quoted ? closing < 0 ? text.length : closing + 1 : start + /^\S*/u.exec(text.slice(start))![0].length;
  return {from, to, query};
}

/** Resolve relative paths on the session machine, never on the viewing OS. */
export function mentionDirectory(query: string) {
  const at = Math.max(query.lastIndexOf('/'), query.lastIndexOf('\\'));
  const prefix = query.slice(0, at + 1), leaf = query.slice(at + 1);
  const base = /^~[\\/]/.test(prefix) ? 'home' : prefix.startsWith('/') || isWindowsPath(prefix) ? 'absolute' : 'cwd';
  return {base, directory: base === 'home' ? prefix.slice(2) : prefix, leaf, prefix};
}

export function fileMentionChoices(listing: DirListing, query: string): FileMentionChoice[] {
  const {leaf, prefix} = mentionDirectory(query), lower = leaf.toLowerCase();
  return listing.entries.filter(entry => (leaf.startsWith('.') || !entry.name.startsWith('.')) && entry.name.toLowerCase().includes(lower))
    .map(entry => ({kind: 'file', name: directoryPrefix(listing.path) + entry.name, label: prefix + entry.name,
      description: entry.dir ? '目录' : '文件', dir: entry.dir, size: entry.size}));
}

/** The selected source rides the ordinary attachment chain; text stays legible. */
export function completeFileMention(text: string, label: string, start = text.length, end = start) {
  const word = fileMention(text, start, end);
  if (!word) return null;
  const name = /[\s"]/u.test(label) ? JSON.stringify(label) : label;
  const suffix = text.slice(word.to), space = /^\s/u.test(suffix) ? '' : ' ';
  return {text: text.slice(0, word.from) + name + space + suffix, cursor: word.from + name.length + 1};
}
