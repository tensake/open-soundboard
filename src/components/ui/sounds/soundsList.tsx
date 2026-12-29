import { For, Show, createEffect, createMemo, createSignal, onSettled } from "solid-js";
import { Pause, Play, Square, Repeat, Shuffle } from "@lucide/solid";
import { TransitionGroup } from "../transition";
import {
  sounds,
  handlePauseResume,
  handleStop,
  handleSeekCommit,
  nextSoundPlaylistMode,
  formatTime,
  type SoundEntry,
  clamp,
  createListNav,
  dashboardFocus,
  setDashboardFocus,
  registerKeybindings,
} from "../../../lib";
import ProgressSlider from "../progressSlider";

function SoundRow(props: {
  path: string;
  selected: boolean;
  ref?: (el: HTMLDivElement) => void;
}) {
  const entry = createMemo<SoundEntry>((previous) => sounds.find((sound) => sound.path === props.path) ?? previous!);

  const [seeking, setSeeking] = createSignal(false);
  const [localCurrent, setLocalCurrent] = createSignal(0);

  const displayCurrent = () => (seeking() ? localCurrent() : entry().current);
  const name = () =>
    entry().path
      ? (entry().path.split(/[\\/]/).pop() ?? entry().path)
      : `Sound ${entry().ids[0]}`;

  return (
    <div
      ref={props.ref}
      class={`flex items-center gap-3 px-4 py-2 border-b border-surface-0 last:border-b-0 border-l-2 transition-colors ${
        props.selected
          ? "bg-surface-0 text-primary-400 border-l-primary-400"
          : "border-l-transparent"
      }`}
    >
      <span class="text-sm truncate w-56 shrink-0 flex items-center gap-1.5">
        {/* Name */}
        <span class="truncate">
          <Show when={entry().ids.length > 1}>
            <span class="text-subtext-0 mr-1">{entry().ids.length}x</span>
          </Show>
          {name()}
        </span>
      </span>

      {/* Controls */}
      <div
        class={`shrink-0 cursor-pointer transition-colors ${
          entry().playlistMode === "disabled"
            ? "text-subtext-0"
            : "text-primary-400"
        }`}
        onClick={(e) => {
          e.stopPropagation();
          nextSoundPlaylistMode(entry().path);
        }}
        title={`Playlist: ${entry().playlistMode}`}
      >
        <Show
          when={entry().playlistMode === "shuffle"}
          fallback={<Repeat class="w-3.5 h-3.5" />}
        >
          <Shuffle class="w-3.5 h-3.5" />
        </Show>
      </div>

      <div
        class="shrink-0 hover:text-blue transition-colors cursor-pointer"
        onClick={() => handlePauseResume(entry())}
      >
        <Show when={entry().paused} fallback={<Pause class="w-4 h-4" />}>
          <Play class="w-4 h-4" />
        </Show>
      </div>
      <div
        class="shrink-0 hover:text-red transition-colors cursor-pointer"
        onClick={() => handleStop(entry())}
      >
        <Square class="w-4 h-4" />
      </div>

      <span class="text-xs font-mono tabular-nums shrink-0 text-subtext-0 select-none">
        {formatTime(displayCurrent())}
      </span>
      <ProgressSlider
        value={displayCurrent()}
        min={0}
        max={entry().total > 0 ? entry().total : 1}
        step={0.1}
        onChange={(v) => setLocalCurrent(v)}
        inputProps={{
          onPointerDown: () => {
            setSeeking(true);
            setLocalCurrent(entry().current);
          },
          onChange: (e) => {
            handleSeekCommit(entry(), parseFloat(e.currentTarget.value));
            setSeeking(false);
          },
        }}
      />
      <span class="text-xs font-mono tabular-nums shrink-0 text-subtext-0 select-none">
        {formatTime(entry().total)}
      </span>
    </div>
  );
}

export default function SoundsList() {
  const reversedPaths = () => [...sounds].map((s) => s.path).reverse();
  const nav = createListNav(reversedPaths, (p) => p);
  const selectedEntry = () => {
    const path = nav.selectedKey();
    return path == null ? undefined : sounds.find((s) => s.path === path);
  };

  createEffect(
    () => [dashboardFocus(), reversedPaths().length] as const,
    ([focus, len]) => {
      if (focus !== "playing") {
        nav.selectByKey(null);
      } else if (len === 0) {
        setDashboardFocus("sounds");
      } else if (!nav.selected()) {
        nav.selectIndex(0);
      }
    },
  );

  onSettled(() => {
    const inPlaying = () => dashboardFocus() === "playing";
    const seek = (delta: number) => {
      const entry = selectedEntry();
      if (entry) handleSeekCommit(entry, clamp(entry.current + delta, 0, entry.total));
    };

    const unbindNav = registerKeybindings(
      {
        j: () => nav.move(1),
        k: () => nav.move(-1),
        ArrowDown: (e) => { e.preventDefault(); nav.move(1); },
        ArrowUp: (e) => { e.preventDefault(); nav.move(-1); },
        h: () => seek(-5),
        l: () => seek(5),
      },
      { enabled: inPlaying, allowRepeat: true },
    );

    const unbindActions = registerKeybindings(
      {
        Enter: () => { const e = selectedEntry(); if (e) handlePauseResume(e); },
        Space: (ev) => {
          ev.preventDefault();
          const e = selectedEntry();
          if (e) handlePauseResume(e);
        },
        s: () => { const e = selectedEntry(); if (e) handleStop(e); },
        r: () => { const e = selectedEntry(); if (e) nextSoundPlaylistMode(e.path); },
        Escape: () => setDashboardFocus("sounds"),
      },
      { enabled: inPlaying },
    );

    return () => {
      unbindNav();
      unbindActions();
    };
  });

  return (
    <div
      class={`max-h-[40vh] overflow-y-auto border-t bg-mantle transition-colors ${
        dashboardFocus() === "playing"
          ? "border-primary-400 ring-1 ring-inset ring-primary-400"
          : "border-surface-0"
      }`}
    >
      <TransitionGroup name="slide-down" exit="slide-up" appear>
        <For each={reversedPaths()} fallback={null}>
          {(path) => (
            <SoundRow
              path={path}
              selected={dashboardFocus() === "playing" && nav.selectedKey() === path}
              ref={nav.setRef(path)}
            />
          )}
        </For>
      </TransitionGroup>
    </div>
  );
}
