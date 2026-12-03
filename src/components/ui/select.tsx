import type { JSX } from "@solidjs/web";
import { omit } from "solid-js";

export function Select(props: JSX.SelectHTMLAttributes<HTMLSelectElement>) {
  const rest = omit(props, "class", "children");

  return (
    <select
      class={`select${props.class ? ` ${props.class}` : ""}`}
      {...rest}
    >
      {props.children}
    </select>
  );
}
