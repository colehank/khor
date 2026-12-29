import { forwardRef, type ComponentProps } from "react";
import { Combobox as GlisseCombobox, MultilineField } from "../../../third-party/glisse/combobox.js";
import { useCoarse } from "@/hooks/use-coarse";
import { cn } from "@/lib/utils";

export type ComboboxProps = ComponentProps<typeof GlisseCombobox>;
export const Combobox = forwardRef<HTMLInputElement, ComboboxProps>(function Combobox({className,...props},ref) {
  return <GlisseCombobox ref={ref} data-khor-glisse="" data-khor-combobox="" data-khor-field="" data-field-size={props.size} className={cn("khor-glisse-control",className)} {...props}/>;
});

export type {ComboboxItem} from "../../../third-party/glisse/combobox.js";

// Reuse the combobox editor when suggestions have independent actions per row.
export const ComboboxField = forwardRef<HTMLTextAreaElement, ComponentProps<typeof MultilineField>>(function ComboboxField({className, size, ...props}, ref) {
  const coarse = useCoarse();
  const fieldSize = size ?? (coarse ? "lg" : "md");
  return <MultilineField ref={ref} size={fieldSize} data-khor-glisse="" data-khor-field="" data-field-size={fieldSize}
    className={cn("khor-glisse-control lg-combobox-field", className)} {...props}/>;
});
