import { For, Show, createMemo, onSettled } from "solid-js";
import { createRequest } from "../../../lib/request";
import {
  refreshAudioApps,
  forwardedApps,
  forwardApp,
  stopForward,
  setForwardVolume,
  handleMicVolumeSlider,
  handleMicPitchSlider,
  handleMicDenoiseToggle,
  handleVolumeSlider,
  handleSpeedSlider,
  soundState,
  micState,
  clamp,
  createListNav,
  registerKeybindings,
} from "../../../lib";
import { AudioApp } from "../../../bindings";
import { Square, SquareChevronRight, Volume2, Mic, Gauge, AudioWaveform, Sparkles } from "@lucide/solid";
import { TransitionGroup } from "../../ui/transition";
import SettingSlider from "../../ui/settings/settingSlider";
import { Button } from "../../ui/button";
import { Checkbox } from "../../ui/checkbox";
import { Slider } from "../../ui/slider";

function ForwardItem(props: {
  app: AudioApp;
  selected: boolean;
  ref?: (el: HTMLDivElement) => void;
  onSelect: (e: MouseEvent) => void;
  onLeave: () => void;
}) {
  const forwarded = () => forwardedApps.find((a) => a.pid === props.app.id);
  return (
    <div
      ref={props.ref}
      class={`flex items-center justify-between gap-4 rounded-xl p-2 transition-colors duration-200 ${
        props.selected ? "bg-primary-400/10" : ""
      }`}
      onMouseMove={props.onSelect}
      onMouseLeave={props.onLeave}
    >
      <div class="flex items-center gap-3">
        <Show
          when={props.app.icon}
          fallback={
            <div class="w-8 h-8 rounded bg-crust flex items-center justify-center text-xl text-primary-400 select-none">
              {props.app.name?.[0] || "?"}
            </div>
          }
        >
          <img
            src={
              props.app.icon
                ? props.app.icon.startsWith("data:")
                  ? props.app.icon
                  : `data:image/png;base64,${props.app.icon}`
                : undefined
            }
            alt={props.app.name}
            class="w-8 h-8 object-contain rounded select-none"
          />
        </Show>

        <div class="flex flex-col">
          <span class="font-medium text-sm">
            {props.app.name || "Unknown Process"}
          </span>
          <span class="text-xs text-neutral-400">PID: {props.app.id}</span>
        </div>
      </div>

      <div class="flex items-center gap-2 select-none">
        <Show when={forwarded()}>
          {(fw) => (
            <>
              <Slider
                min="0"
                max="1"
                step="0.01"
                value={fw().volume}
                onInput={(e) =>
                  setForwardVolume(fw().id, parseFloat(e.currentTarget.value))
                }
              />

              <Button
                onClick={() => stopForward(fw().id)}
              >
                <Square class="w-4 h-4" />
                Stop
              </Button>
            </>
          )}
        </Show>

        <Show when={!forwarded()}>
          <Button
            onClick={() => forwardApp(props.app)}
          >
            <SquareChevronRight class="w-4 h-4" /> Forward
          </Button>
        </Show>
      </div>
    </div>
  );
}

export default function Audio() {
  const [apps, { refetch, loading, error }] = createRequest(refreshAudioApps);
  const visibleApps = createMemo<AudioApp[]>(() => {
    const list = [...(apps() ?? [])];
    for (const fw of forwardedApps) {
      if (!list.some((a) => a.id === fw.pid)) {
        list.push({ id: fw.pid, name: fw.name, icon: fw.icon });
      }
    }
    return list.sort(
      (a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()) || a.id - b.id,
    );
  });
  const appNav = createListNav(visibleApps, (a) => String(a.id));
  let lastMouse = { x: -1, y: -1 };

  const selectAppOnMouseMove = (id: string, e: MouseEvent) => {
    if (e.clientX === lastMouse.x && e.clientY === lastMouse.y) return;
    lastMouse = { x: e.clientX, y: e.clientY };
    appNav.selectByKey(id);
  };

  onSettled(() => {
    const interval = setInterval(() => {
      if (!loading() && !error()) {
        refetch();
      }
    }, 5000);

    return () => clearInterval(interval);
  });

  // Hotkeys
  onSettled(() => {
    const adjustAppVolume = (delta: number) => {
      const app = appNav.selected();
      const fw = app && forwardedApps.find((a) => a.pid === app.id);
      if (fw) void setForwardVolume(fw.id, clamp(fw.volume + delta, 0, 1));
    };

    const unbindNav = registerKeybindings(
      {
        j: () => appNav.move(1),
        k: () => appNav.move(-1),
        ArrowDown: (e) => { e.preventDefault(); appNav.move(1); },
        ArrowUp: (e) => { e.preventDefault(); appNav.move(-1); },
        h: () => adjustAppVolume(-0.05),
        l: () => adjustAppVolume(0.05),
      },
      { allowRepeat: true },
    );

    const unbindActions = registerKeybindings({
      Enter: () => {
        const app = appNav.selected();
        if (!app) return;
        const fw = forwardedApps.find((a) => a.pid === app.id);
        if (fw) void stopForward(fw.id);
        else void forwardApp(app);
      },
      Escape: () => appNav.selectByKey(null),
    });

    return () => {
      unbindNav();
      unbindActions();
    };
  });

  return (
    <div class="flex h-full flex-col gap-4 p-4 overflow-y-auto">
      <div class="grid grid-cols-2 gap-4">
        <div class="rounded-xl bg-mantle p-4 flex flex-col gap-3">
          <div class="flex items-center gap-4">
            <Volume2 class="w-6 h-6 text-primary-400 shrink-0" />
            <SettingSlider
              class="flex-1 min-w-0"
              label="Sound volume"
              min={0}
              max={100}
              step={1}
              value={soundState.volume}
              onInput={handleVolumeSlider}
              valueLabel={`${soundState.volume}%`}
            />
          </div>

          <div class="flex flex-col gap-3 pt-3 border-t border-surface-0">
            <div class="flex items-center gap-4">
              <Gauge class="w-5 h-5 text-primary-400 shrink-0 mx-0.5" />
              <SettingSlider
                class="flex-1 min-w-0"
                label="Sound speed"
                min={0.5}
                max={2.5}
                step={0.05}
                value={soundState.speed}
                onInput={handleSpeedSlider}
                valueLabel={`${soundState.speed}x`}
              />
            </div>
          </div>
        </div>

        <div class="rounded-xl bg-mantle p-4 flex flex-col gap-3">
          <div class="flex items-center gap-4">
            <Mic class="w-6 h-6 text-primary-400 shrink-0" />
            <SettingSlider
              class="flex-1 min-w-0"
              label="Microphone volume"
              min={0}
              max={300}
              step={1}
              value={micState.volume}
              onInput={handleMicVolumeSlider}
              valueLabel={`${micState.volume}%`}
            />
          </div>

          <div class="flex flex-col gap-3 pt-3 border-t border-surface-0">
            <div class="flex items-center gap-4">
              <AudioWaveform class="w-5 h-5 text-primary-400 shrink-0 mx-0.5" />
              <SettingSlider
                class="flex-1 min-w-0"
                label="Microphone pitch"
                min={-12}
                max={12}
                step={1}
                value={micState.pitch}
                onInput={handleMicPitchSlider}
                valueLabel={`${micState.pitch} st`}
              />
            </div>

            <div class="flex items-center gap-4 pt-1">
              <Sparkles class="w-5 h-5 text-primary-400 shrink-0 mx-0.5" />
              <div class="flex items-center justify-between gap-2 flex-1 min-w-0">
                <span class="text-sm text-subtext-0">Noise Suppression (DeepFilterNet3)</span>
                <Checkbox
                  checked={micState.denoise}
                  onInput={handleMicDenoiseToggle}
                />
              </div>
            </div>
          </div>
        </div>
      </div>

      <div class="rounded-xl bg-mantle p-4 flex flex-col gap-2">
        <div class="mb-2 select-none">
          <span class="text-md font-medium text-subtext-1">Application sound forwarding</span>
        </div>

        <Show when={error()}>
          <span class="text-sm text-warn">{String(error())}</span>
        </Show>

        <Show when={!error()}>
          <Show when={!loading() && visibleApps().length === 0}>
            <div class="text-sm text-subtext-1">
              Could not find any apps that are currently playing any audio.
            </div>
          </Show>
          <TransitionGroup name="slide-down" appear>
            <div class="flex flex-col gap-1">
              <For each={visibleApps()}>
                {(app) => (
                  <ForwardItem
                    app={app}
                    selected={appNav.selectedKey() === String(app.id)}
                    ref={appNav.setRef(String(app.id))}
                    onSelect={(e) => selectAppOnMouseMove(String(app.id), e)}
                    onLeave={() => appNav.selectByKey(null)}
                  />
                )}
              </For>
            </div>
          </TransitionGroup>
        </Show>
      </div>
    </div>
  );
}
