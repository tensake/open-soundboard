import type { JSX } from "@solidjs/web";
import { omit } from "solid-js";

export function Textarea(props: JSX.TextareaHTMLAttributes<HTMLTextAreaElement>) {
  const rest = omit(props, "class", "children");

  return (
    <textarea
      class={`textarea${props.class ? ` ${props.class}` : ""}`}
      {...rest}
    >
      {props.children}
    </textarea>
  );
}
