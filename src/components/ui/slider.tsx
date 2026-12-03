import type { JSX } from "@solidjs/web";
import { omit } from "solid-js";

export function Slider(props: JSX.InputHTMLAttributes<HTMLInputElement>) {
  const rest = omit(props, "class");

  return (
    <input
      type="range"
      class={`slider${props.class ? ` ${props.class}` : ""}`}
      {...rest}
    />
  );
}
