import type { JSX } from "@solidjs/web";
import { omit } from "solid-js";

export function Button(props: JSX.ButtonHTMLAttributes<HTMLButtonElement>) {
  const rest = omit(props, "class", "children");

  return (
    <button
      class={`btn${props.class ? ` ${props.class}` : ""}`}
      {...rest}
    >
      {props.children}
    </button>
  );
}
