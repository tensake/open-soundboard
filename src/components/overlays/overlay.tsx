import { Show } from "solid-js";
import type { JSX } from "@solidjs/web";

interface OverlayProps {
  open: boolean;
  onClose?: () => void;
  class?: string;
  children: JSX.Element;
}

export default function Overlay(props: OverlayProps) {
  return (
    <Show when={props.open}>
      <div
        class="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
        onClick={() => props.onClose?.()}
      >
        <div
          class={`bg-surface-0 rounded-lg shadow-xl ${props.class ?? "p-6"}`}
          onClick={(e) => e.stopPropagation()}
        >
          {props.children}
        </div>
      </div>
    </Show>
  );
}
