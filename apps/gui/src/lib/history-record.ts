import type { HistoryRecordChunk } from '@/gen/bindings/HistoryRecordChunk';

/** atob returns one code unit per byte. Avoid an iterator and a callback
 * per byte while a mounted record is being reconstructed in chunks. */
export function recordBytes(binary: string) {
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

export function decodeRecordSection(chunk: HistoryRecordChunk, decoder: TextDecoder): string {
  const bytes = recordBytes(atob(chunk.data));
  return decoder.decode(bytes, { stream: chunk.next !== null });
}
