import { For, Show, Switch, Match, createEffect, createSignal } from "solid-js";
import { AlertCircle, Download, ListMusic, Loader2, Music } from "@lucide/solid";
import type { UrlDownloadItem, UrlProbeResult } from "../../bindings";
import { formatTime, readableBytes, readableMilisecs } from "../../lib";
import { Button } from "../ui/button";
import { Checkbox } from "../ui/checkbox";
import Overlay from "./overlay";

export type YtdlpModalState =
  | { phase: "closed" }
  | { phase: "loading"; url: string }
  | { phase: "error"; message: string }
  | { phase: "ready"; result: UrlProbeResult; destination: string };

interface YtdlpOverlayProps {
  state: YtdlpModalState;
  onConfirm: (items: UrlDownloadItem[]) => void;
  onClose: () => void;
}

export default function YtdlpOverlay(props: YtdlpOverlayProps) {
  const [selected, setSelected] = createSignal<Set<string>>(new Set());
  const [rangeStart, setRangeStart] = createSignal(0);
  const [rangeEnd, setRangeEnd] = createSignal(0);

  const isOpen = () => props.state.phase !== "closed";
  const readyResult = () =>
    props.state.phase === "ready" ? props.state.result : null;
  const singleEntry = () => {
    const res = readyResult();
    return res && !res.is_playlist ? res.entries[0] : undefined;
  };
  const durationSecs = () => (singleEntry()?.duration ?? 0) / 1000;
  const rangeStep = () => (durationSecs() > 0 && durationSecs() < 10 ? 0.1 : 1);
  const allSelected = () => {
    const res = readyResult();
    return !!res && res.entries.length > 0 && selected().size === res.entries.length;
  };

  createEffect(
    () => props.state,
    (state) => {
      if (state.phase === "ready") {
        setSelected(new Set(state.result.entries.map((e) => e.url)));
        const dur = !state.result.is_playlist
          ? (state.result.entries[0]?.duration ?? 0) / 1000
          : 0;
        setRangeStart(0);
        setRangeEnd(dur);
      }
    },
  );

  const toggleItem = (url: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(url)) next.delete(url);
      else next.add(url);
      return next;
    });
  };

  const toggleAll = () => {
    const res = readyResult();
    if (!res) return;
    if (allSelected()) setSelected(new Set<string>());
    else setSelected(new Set(res.entries.map((e) => e.url)));
  };

  const confirmSelection = () => {
    const res = readyResult();
    if (!res) return;

    if (!res.is_playlist) {
      const entry = res.entries[0];
      if (!entry) return;
      const total = durationSecs();
      const trimmed = total > 0 && (rangeStart() > 0 || rangeEnd() < total);
      props.onConfirm([
        {
          url: entry.url,
          title: entry.title,
          start_secs: trimmed ? rangeStart() : null,
          end_secs: trimmed ? rangeEnd() : null,
        },
      ]);
      return;
    }

    const picked = res.entries
      .filter((e) => selected().has(e.url))
      .map((e) => ({
        url: e.url,
        title: e.title,
        start_secs: null,
        end_secs: null,
      }));
    if (!picked.length) return;
    props.onConfirm(picked);
  };

  createEffect(
    () => props.state.phase,
    (phase) => {
      if (phase === "closed") return;
      const handleKeyDown = (e: KeyboardEvent) => {
        if (e.key === "Escape") {
          e.preventDefault();
          props.onClose();
        } else if (e.key === "Enter" && phase === "ready") {
          e.preventDefault();
          confirmSelection();
        }
      };
      window.addEventListener("keydown", handleKeyDown);
      return () => window.removeEventListener("keydown", handleKeyDown);
    },
  );

  return (
    <Overlay
      open={isOpen()}
      onClose={props.onClose}
      class="p-6 w-full max-w-xl max-h-[80vh] flex flex-col gap-4"
    >
      <Switch>
        <Match when={props.state.phase === "loading"}>
          <div class="flex flex-col items-center gap-3 py-6 text-center">
            <Loader2 class="w-8 h-8 text-primary-400 animate-spin" />
            <p class="text-text font-medium">Fetching media info...</p>
            <p class="text-subtext-0 text-xs truncate max-w-md">
              {props.state.phase === "loading" ? props.state.url : ""}
            </p>
          </div>
        </Match>

        <Match when={props.state.phase === "error"}>
          <div class="flex flex-col items-center gap-3 py-4 text-center">
            <AlertCircle class="w-8 h-8 text-red" />
            <p class="text-text font-medium">Could not load URL</p>
            <p class="text-subtext-0 text-sm wrap-break-word max-h-40 overflow-y-auto w-full">
              {props.state.phase === "error" ? props.state.message : ""}
            </p>
            <Button onClick={props.onClose}>Close</Button>
          </div>
        </Match>

        <Match when={props.state.phase === "ready"}>
          {() => {
            const state = () => props.state as Extract<YtdlpModalState, { phase: "ready" }>;
            const first = () => state().result.entries[0];
            const startPct = () =>
              durationSecs() > 0 ? (rangeStart() / durationSecs()) * 100 : 0;
            const endPct = () =>
              durationSecs() > 0 ? (rangeEnd() / durationSecs()) * 100 : 100;

            return (
              <>
                <div class="flex items-center justify-between gap-2 shrink-0">
                  <div class="flex items-center gap-2 min-w-0">
                    <Show
                      when={state().result.is_playlist}
                      fallback={<Music class="w-5 h-5 text-primary-400 shrink-0" />}
                    >
                      <ListMusic class="w-5 h-5 text-primary-400 shrink-0" />
                    </Show>
                    <h2 class="text-text font-medium truncate">
                      {state().result.is_playlist
                        ? state().result.title
                        : "Download audio"}
                    </h2>
                  </div>
                  <Show when={state().result.is_playlist}>
                    <button
                      class="text-xs text-primary-400 hover:underline shrink-0 cursor-pointer"
                      onClick={toggleAll}
                    >
                      {allSelected() ? "Unselect all" : "Select all"}
                    </button>
                  </Show>
                </div>

                <Show
                  when={state().result.is_playlist}
                  fallback={
                    <div class="flex flex-col gap-3 text-sm bg-mantle rounded-md p-3 border border-surface-0">
                      <div class="flex flex-col gap-1">
                        <p class="text-text font-medium truncate">{first()?.title}</p>
                        <p class="text-xs text-subtext-0 font-mono truncate">
                          {first()?.filename}
                        </p>
                        <div class="flex flex-wrap items-center gap-3 text-xs text-subtext-0 pt-1">
                          <Show when={(first()?.duration ?? 0) > 0}>
                            <span>{readableMilisecs(first()!.duration)}</span>
                          </Show>
                          <Show when={first()?.ext}>
                            <span>
                              {first()!.ext!.toUpperCase()}
                              {first()!.acodec ? ` (${first()!.acodec})` : ""}
                            </span>
                          </Show>
                          <Show when={first()?.will_convert}>
                            <span class="text-primary-400">Converts to MP3</span>
                          </Show>
                          <Show when={(first()?.filesize ?? 0) > 0}>
                            <span>{readableBytes(first()!.filesize)}</span>
                          </Show>
                        </div>
                      </div>

                      <Show when={durationSecs() > 0}>
                        <div class="flex flex-col gap-1.5 pt-2 border-t border-surface-0">
                          <div class="flex items-center justify-between text-xs text-subtext-0 tabular-nums">
                            <span>{formatTime(rangeStart())}</span>
                            <span class="text-text font-medium">
                              Section: {formatTime(Math.max(0, rangeEnd() - rangeStart()))}
                            </span>
                            <span>{formatTime(rangeEnd())}</span>
                          </div>
                          <div class="relative h-5 flex items-center select-none">
                            <div class="h-1 w-full rounded bg-surface-1" />
                            <div
                              class="absolute h-1 rounded bg-primary-400"
                              style={{
                                left: `${startPct()}%`,
                                width: `${Math.max(0, endPct() - startPct())}%`,
                              }}
                            />
                            <input
                              type="range"
                              class="dual-range"
                              min={0}
                              max={durationSecs()}
                              step={rangeStep()}
                              value={rangeStart()}
                              onInput={(e) => {
                                const val = parseFloat(e.currentTarget.value);
                                setRangeStart(
                                  Math.min(val, Math.max(0, rangeEnd() - rangeStep())),
                                );
                              }}
                            />
                            <input
                              type="range"
                              class="dual-range"
                              min={0}
                              max={durationSecs()}
                              step={rangeStep()}
                              value={rangeEnd()}
                              onInput={(e) => {
                                const val = parseFloat(e.currentTarget.value);
                                setRangeEnd(
                                  Math.max(val, Math.min(durationSecs(), rangeStart() + rangeStep())),
                                );
                              }}
                            />
                          </div>
                        </div>
                      </Show>
                    </div>
                  }
                >
                  <div class="flex flex-col min-h-0 flex-1 overflow-y-auto rounded-md border border-surface-0 bg-base max-h-72">
                    <For each={state().result.entries}>
                      {(entry, i) => (
                        <div
                          class={`flex items-center gap-3 px-3 py-1.5 cursor-pointer transition-colors border-b border-surface-0 last:border-b-0 ${
                            i() % 2 !== 0 ? "bg-(--background-color)" : "bg-mantle"
                          } hover:bg-surface-0`}
                          onClick={() => toggleItem(entry.url)}
                        >
                          <Checkbox
                            checked={selected().has(entry.url)}
                            onInput={(e) => {
                              e.stopPropagation();
                              toggleItem(entry.url);
                            }}
                            onClick={(e) => e.stopPropagation()}
                          />
                          <span class="text-sm text-text truncate flex-1">
                            {entry.title}
                          </span>
                          <Show when={entry.duration > 0}>
                            <span class="text-xs text-subtext-0 shrink-0 tabular-nums">
                              {readableMilisecs(entry.duration)}
                            </span>
                          </Show>
                        </div>
                      )}
                    </For>
                  </div>
                </Show>

                <div class="text-xs text-subtext-0 truncate">
                  Save to: <span class="font-mono text-text">{state().destination}</span>
                </div>

                <div class="flex items-center justify-end gap-2 shrink-0">
                  <Button onClick={props.onClose}>Cancel</Button>
                  <Button
                    onClick={confirmSelection}
                    disabled={state().result.is_playlist && selected().size === 0}
                  >
                    <Download class="w-4 h-4" />
                    {state().result.is_playlist
                      ? `Download (${selected().size})`
                      : "Download"}
                  </Button>
                </div>
              </>
            );
          }}
        </Match>
      </Switch>
    </Overlay>
  );
}
