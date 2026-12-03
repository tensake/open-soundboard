import {
  createListTransition,
  createSwitchTransition,
  type TransitionMode,
} from "@solid-primitives/transition-group";
import { children, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";

type Motion = "fade" | "slide-up" | "slide-down";

function animate(el: Element, name: Motion, phase: "enter" | "exit", done: () => void) {
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) {
    queueMicrotask(done);
    return;
  }

  const active = `${name}-${phase}-active`;
  const from = `${name}-${phase}`;
  const to = `${name}-${phase}-to`;
  el.classList.add(active, from);

  function start() {
    el.classList.remove(from);
    el.classList.add(to);
    const finish = () => {
      el.classList.remove(active, to);
      done();
    };
    const animations = el.getAnimations();
    if (!animations.length) {
      finish();
      return;
    }
    const timeout = setTimeout(finish, 350);
    void Promise.allSettled(animations.map((animation) => animation.finished)).then(() => {
      clearTimeout(timeout);
      if (el.classList.contains(to)) finish();
    });
  }

  if (phase === "enter") {
    requestAnimationFrame(() => requestAnimationFrame(start));
  } else {
    requestAnimationFrame(start);
  }
}

export function Transition(props: { name: Motion; mode?: TransitionMode; children: JSX.Element }) {
  const content = children(() => props.children);
  const rendered = createSwitchTransition(() => content.toArray().find((item) => item instanceof Element), {
    mode: props.mode,
    onEnter: (el, done) => animate(el, props.name, "enter", done),
    onExit: (el, done) => animate(el, props.name, "exit", done),
  });
  return <>{rendered()}</>;
}

export function TransitionGroup(props: { name: Motion; exit?: Motion; appear?: boolean; children: JSX.Element }) {
  const content = children(() => props.children);
  let mounted = true;
  onCleanup(() => { mounted = false; });
  const rendered = createListTransition(() => content.toArray().filter((item) => item instanceof Element), {
    appear: props.appear,
    exitMethod: "keep-index",
    onChange: ({ added, removed, finishRemoved }) => {
      for (const el of added) animate(el, props.name, "enter", () => {});
      for (const el of removed) {
        animate(el, props.exit ?? props.name, "exit", () => {
          if (mounted) finishRemoved([el]);
        });
      }
    },
  });
  return <>{rendered()}</>;
}
