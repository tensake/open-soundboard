import type { JSX } from "@solidjs/web";
import { omit } from "solid-js";

export function Checkbox(props: JSX.InputHTMLAttributes<HTMLInputElement>) {
  const rest = omit(props, "class");

  return (
    <input
      type="checkbox"
      class={`checkbox${props.class ? ` ${props.class}` : ""}`}
      {...rest}
    />
  );
}
