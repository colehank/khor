import type { ReactNode } from "react";
import { RadioGroup, SegmentedControl as GlisseSegmentedControl } from "glisse";

import { useCoarse } from "@/hooks/use-coarse";
import { feel } from "@/lib/haptics";
import { cn } from "@/lib/utils";

export const SEGMENTS_MAX = 4;
export type Segment<K extends string = string> = {
  key: K;
  label: ReactNode;
  disabled?: boolean;
  title?: string;
  mark?: Record<string, string | boolean | undefined>;
};

export function SegmentedControl<K extends string>({ label, value, options, onChange, mark, className, appearance = "standard" }: {
  label: string;
  value: K;
  options: Segment<K>[];
  onChange: (key: K) => void;
  mark?: Record<string, string | boolean | undefined>;
  className?: string;
  appearance?: "standard" | "glass";
}) {
  const coarse = useCoarse();
  const items = options.map(option => ({ value: option.key, disabled: option.disabled,
    label: <span data-segment={option.key} data-on={option.key === value} title={option.title} {...option.mark}>{option.label}</span> }));
  const props = {
    "aria-label": label, "data-segmented": "", "data-khor-glisse": "", "data-appearance": appearance,
    ...mark, value, items,
    onValueChange: (next: string) => { if (next !== value) { feel("selection"); onChange(next as K); } },
    className: cn("khor-glisse-control max-w-full min-w-0", className),
  };
  // The SDK segmented lens has no disabled-item API. Its native RadioGroup
  // preserves this contract and keyboard/form behavior for those groups.
  return options.some(option => option.disabled)
    ? <RadioGroup {...props} orientation="horizontal" />
    : <GlisseSegmentedControl {...props} size={coarse ? "lg" : "md"} />;
}
