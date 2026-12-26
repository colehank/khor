/**
 * The small, dependency-free part of Office preview discovery.
 *
 * Keep this module separate from `OfficePreview`.  Workspace and file
 * navigation need to answer whether a path is an Office document before a
 * preview is mounted.  Importing that answer must not pull the full reader,
 * its panels, and the parser runtime into the startup chunk.
 */

export const OFFICE_PREVIEW_LIMIT = 16 * 1024 * 1024;

export type OfficeFormat = "docx" | "pptx" | "xlsx";
export type OfficeFailure = "unavailable" | "too-large";

export function officeFormat(path: string): OfficeFormat | null {
  const name = path.split(/[\\/]/).pop() ?? "";
  const dot = name.lastIndexOf(".");
  const extension = dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
  return extension === "docx" || extension === "pptx" || extension === "xlsx" ? extension : null;
}
