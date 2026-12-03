import type { JSX } from "@solidjs/web";
import { omit } from "solid-js";

export function Divider(props: JSX.HTMLAttributes<HTMLHRElement>) {
  const rest = omit(props, "class");

  return (
    <hr
      class={`divider${props.class ? ` ${props.class}` : ""}`}
      {...rest}
    />
  );
}
