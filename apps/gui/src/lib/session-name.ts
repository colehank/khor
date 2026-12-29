import { sessionCwd, type SessionDirectory } from "./session-cwd";

/** Only legacy rows without a title need a directory fallback. OSC titles
 * are a program's transient UI and must never replace this identity. */
export function sessionName(row: SessionDirectory & { title: string }): string {
  if (row.title.trim()) return row.title;
  const cwd = sessionCwd(row);
  if (!cwd) return row.title;
  return cwd.split(/[\\/]/).filter(Boolean).at(-1) ?? cwd;
}
