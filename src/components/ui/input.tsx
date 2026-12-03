import type { JSX } from "@solidjs/web";
import { omit } from "solid-js";

export function Input(props: JSX.InputHTMLAttributes<HTMLInputElement>) {
  const rest = omit(props, "class");

  return (
    <input
      class={`input${props.class ? ` ${props.class}` : ""}`}
      {...rest}
    />
  );
}
