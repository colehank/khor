import type { ComponentType, ReactNode } from 'react';
import type { KindMark } from '@/components/FaceMark';

export type AtlasProps = {
  onNew: (at?: {machine: string; dir?: string}) => void;
  onOpen: (id: string) => void;
  onChange: (removed?: string) => void;
};

export type SessionSetupLab = {
  start: 'create' | 'atlas' | 'import' | 'map';
  mount: (slot: HTMLDivElement | null) => void;
  render: (tabs: ReactNode) => ReactNode;
  mark: KindMark;
  importLabel: ReactNode;
  Atlas: ComponentType<AtlasProps>;
};

/** Only the frontend Lab can supply the experimental session directory. */
export function getSessionSetupLab(): SessionSetupLab | null {
  return null;
}
