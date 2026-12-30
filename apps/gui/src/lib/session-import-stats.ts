import type {ImportRow} from '@/api';
import {gui} from '@/gen/catalog';

/** Keep the directory's secondary facts compact and stable across rows. */
export const formatImportBytes=(bytes:bigint|number)=>{
  const value=typeof bytes==='bigint'?Number(bytes):bytes;
  if(value<1024)return `${value} B`;
  if(value<1024*1024)return `${(value/1024).toFixed(1)} KB`;
  if(value<1024*1024*1024)return `${(value/(1024*1024)).toFixed(1)} MB`;
  return `${(value/(1024*1024*1024)).toFixed(1)} GB`;
};
export const importRowStats=(row:ImportRow)=>{
  const parts:string[]=[];
  // Zero is the old adapter's "could not count" sentinel. A real empty
  // transcript has no useful message fact for this compact row either, so
  // keep the metadata sparse instead of presenting an unverified 0.
  if(row.message_count!=null&&row.message_count.toString()!=='0')parts.push(gui.import_message_count(row.message_count.toLocaleString()));
  if(row.size_bytes!=null)parts.push(formatImportBytes(row.size_bytes));
  return parts.join(' · ');
};
