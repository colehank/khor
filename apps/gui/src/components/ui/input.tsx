import * as React from "react";
import { Input as GlisseInput, SearchField as GlisseSearchField } from "glisse";

import { IconSearch } from "@/components/icons";
import { cn } from "@/lib/utils";

type NativeInputProps = Omit<React.ComponentProps<"input">, "size" | "value" | "defaultValue">;
export type InputProps = NativeInputProps & {
  value?: React.ComponentProps<"input">["value"];
  defaultValue?: React.ComponentProps<"input">["defaultValue"];
  size?: number | "sm" | "md" | "lg";
  icon?: React.ReactNode;
  trailing?: React.ReactNode;
  clearable?: boolean;
  onValueChange?: (value: string) => void;
};

const textValue = (value: InputProps["value"]) => value === undefined ? undefined : String(value);

function fieldProps({ className, onChange, onInput, onValueChange, clearable, value, defaultValue, size, ...props }: InputProps) {
  return {
    ...props,
    size: typeof size === "number" ? undefined : size,
    value: textValue(value), defaultValue: textValue(defaultValue),
    onValueChange,
    // Native consumers receive the real input/currentTarget, including
    // selection and IME. Never fabricate an event from a value callback.
    onInput: (event: React.InputEvent<HTMLInputElement>) => {
      onInput?.(event);
      onChange?.(event as unknown as React.ChangeEvent<HTMLInputElement>);
    },
    // SDK clearing emits a value, not an input event. Existing event-only
    // consumers retain their original no-clear-button behavior.
    clearable: !onChange && (clearable ?? true),
    "data-slot": "input",
    "data-khor-glisse": "",
    className: cn("khor-glisse-control w-full min-w-0", className),
  };
}

const Input = React.forwardRef<HTMLInputElement, InputProps>(function Input(props, ref) {
  return <GlisseInput ref={ref} {...fieldProps(props)} />;
});

const SearchField = React.forwardRef<HTMLInputElement, InputProps>(function SearchField(props, ref) {
  return <GlisseSearchField ref={ref} icon={<IconSearch />} {...fieldProps(props)} />;
});

export { Input, SearchField };
