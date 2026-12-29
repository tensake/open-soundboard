import {
  hotkeys,
  refetchHotkeys,
  registerHotkey,
  CONTROL_ACTIONS,
  SETTINGS_TABS,
  customCss,
  applyCustomCss,
  saveCustomCss,
  setAutoStart,
  setNormalization,
  autoStart,
  soundState,
  micState,
  setMicState,
  normalization,
  handleSpeedSlider,
  unwrap,
  cycleIndex,
  registerKeybindings,
  setHotkeyCaptureActive,
} from "../../../lib";
import { HotKeyEntry, commands } from "../../../bindings";
import { For, createEffect, createSignal, onCleanup, onSettled, Switch, Match } from "solid-js";
import HotkeyOverlay from "../../overlays/hotkeyOverlay";
import HotKeyItem from "../../ui/hotkeys/hotkeyItem";
import SettingSlider from "../../ui/settings/settingSlider";
import SettingToggle from "../../ui/settings/settingToggle";
import SidebarTab from "../../ui/settings/sidebarTab";
import { Transition } from "../../ui/transition";
import { Button } from "../../ui/button";
import { Textarea } from "../../ui/textarea";
import NoctaliaHelp from "../../ui/settings/noctaliaHelp";

export default function Settings() {
  const [activeTab, setActiveTab] = createSignal("general");
  const [draftCss, setDraftCss] = createSignal("");
  const [capturingHotkey, setCapturingHotkey] =
    createSignal<HotKeyEntry | null>(null);
  let contentEl: HTMLDivElement | undefined;
  let activeControlEl: HTMLElement | undefined;
  let activeRowEl: HTMLElement | undefined;
  let controlIdx = -1;
  let rowSubIdx = 0;

  const HIGHLIGHT = ["ring-2", "ring-primary-400", "ring-offset-1", "ring-offset-base"];

  const getRowItems = (row: HTMLElement) =>
    Array.from(row.querySelectorAll<HTMLElement>("button:not(:disabled), [data-kb-item]"));

  const setActiveControl = (el: HTMLElement | undefined) => {
    activeControlEl?.classList.remove(...HIGHLIGHT);
    activeControlEl = el;
    activeControlEl?.classList.add(...HIGHLIGHT);
    activeControlEl?.scrollIntoView({ block: "nearest" });
  };

  const clearHighlight = () => {
    setActiveControl(undefined);
    activeRowEl = undefined;
    controlIdx = -1;
    rowSubIdx = 0;
  };

  const getControls = () =>
    Array.from(
      contentEl?.querySelectorAll<HTMLElement>(
        "input, textarea, button:not(:disabled), [data-kb-row]",
      ) ?? [],
    ).filter((el) => el.hasAttribute("data-kb-row") || !el.closest("[data-kb-row]"));

  const moveControl = (delta: number) => {
    const items = getControls();
    if (!items.length) return;
    controlIdx = controlIdx === -1 ? (delta > 0 ? 0 : items.length - 1) : cycleIndex(controlIdx, delta, items.length);
    const target = items[controlIdx];
    if (target.hasAttribute("data-kb-row")) {
      activeRowEl = target;
      const rowItems = getRowItems(target);
      // Default to the binding badge on the right; `h` moves left to delete
      rowSubIdx = Math.max(0, rowItems.length - 1);
      setActiveControl(rowItems[rowSubIdx]);
    } else {
      activeRowEl = undefined;
      rowSubIdx = 0;
      setActiveControl(target);
    }
  };

  const moveHorizontal = (dir: number) => {
    if (activeRowEl) {
      const rowItems = getRowItems(activeRowEl);
      if (rowItems.length < 2) return;
      rowSubIdx = cycleIndex(rowSubIdx, dir, rowItems.length);
      setActiveControl(rowItems[rowSubIdx]);
      return;
    }
    if (!(activeControlEl instanceof HTMLInputElement) || activeControlEl.type !== "range") return;
    if (dir > 0) activeControlEl.stepUp();
    else activeControlEl.stepDown();
    activeControlEl.dispatchEvent(new Event("input", { bubbles: true }));
  };

  const switchSettingsTab = (delta: number) => {
    const idx = SETTINGS_TABS.findIndex((t) => t.id === activeTab());
    setActiveTab(SETTINGS_TABS[cycleIndex(idx, delta, SETTINGS_TABS.length)].id);
    clearHighlight();
  };

  createEffect(capturingHotkey, (hk) => { setHotkeyCaptureActive(hk !== null); });
  onCleanup(() => setHotkeyCaptureActive(false));

  // Hotkeys
  onSettled(() => {
    const unbindNav = registerKeybindings(
      {
        j: () => moveControl(1),
        k: () => moveControl(-1),
        ArrowDown: (e) => { e.preventDefault(); moveControl(1); },
        ArrowUp: (e) => { e.preventDefault(); moveControl(-1); },
        h: () => moveHorizontal(-1),
        l: () => moveHorizontal(1),
      },
      { allowRepeat: true },
    );

    const unbindActions = registerKeybindings({
      Tab: (e) => { e.preventDefault(); switchSettingsTab(1); },
      "Shift+Tab": (e) => { e.preventDefault(); switchSettingsTab(-1); },
      Enter: (e) => {
        if (!activeControlEl) return;
        if (activeControlEl instanceof HTMLTextAreaElement || (activeControlEl instanceof HTMLInputElement && activeControlEl.type === "text")) {
          e.preventDefault();
          activeControlEl.focus();
        } else {
          activeControlEl.click();
        }
      },
      Escape: () => clearHighlight(),
    });

    return () => {
      unbindNav();
      unbindActions();
    };
  });

  const handleCapture = async (binding: string) => {
    const current = capturingHotkey();
    if (!current) return;

    if (current.id) {
      await commands.updateHotkey({
        id: current.id,
        binding,
        kind: current.kind,
        context: current.context,
      });
      refetchHotkeys();
    } else {
      await registerHotkey({
        id: crypto.randomUUID(),
        binding,
        kind: current.kind,
        context: current.context,
      });
    }

    setCapturingHotkey(null);
  };

  return (
    <div class="flex h-full overflow-y-auto">
      <HotkeyOverlay
        capturingFor={capturingHotkey() ? capturingHotkey()!.context : null}
        onCapture={handleCapture}
        onCancel={() => setCapturingHotkey(null)}
      />

      {/* Sidebar */}
      <nav class="w-48 shrink-0 p-3 flex flex-col gap-0.5 border-r border-surface-0">
        <For each={SETTINGS_TABS}>
          {(tab) => (
            <SidebarTab
              label={tab.label}
              active={activeTab() === tab.id}
              onClick={() => setActiveTab(tab.id)}
            />
          )}
        </For>
      </nav>

      {/* Content */}
      <div ref={(el) => (contentEl = el)} class="flex-1 overflow-y-auto p-6">
        <Transition name="fade" mode="out-in">
          <Switch>
            {/* Audio tab */}
            <Match when={activeTab() === "general"}>
              <div class="flex flex-col gap-4">
                <h1 class="text-2xl font-bold mb-4">General Settings</h1>

                <div class="flex flex-col gap-4">
                  <h2 class="text-lg font-medium">Effects</h2>

                  <SettingSlider
                    label="Sound Speed"
                    min={0.5}
                    max={2.5}
                    step={0.05}
                    value={soundState.speed}
                    onInput={handleSpeedSlider}
                    valueLabel={`${soundState.speed}x`}
                  />

                  <SettingSlider
                    label="Microphone Pitch"
                    min={-12}
                    max={12}
                    step={1}
                    value={micState.pitch}
                    onInput={(e) => {
                      const v = Number(e.currentTarget.value);
                      setMicState((state) => { state.pitch = v; });
                      commands.setMicPitch(v);
                    }}
                    valueLabel={`${micState.pitch} st`}
                  />
                </div>

                <SettingToggle
                  title="Normalize sound volume"
                  description="Normalize sound volume, so that loud sounds are quieter and quiet sounds are louder."
                  checked={normalization() ?? false}
                  onInput={(e) => setNormalization(e.currentTarget.checked)}
                />
              </div>
            </Match>

            {/* Appearance tab */}
            <Match when={activeTab() === "appearance"}>
              <div>
                <h1 class="text-2xl font-bold mb-4">Appearance</h1>

                <div class="max-w-xl flex flex-col gap-2">
                  <div class="flex items-center justify-between">
                    <h2 class="text-lg font-medium mb-1">Custom CSS</h2>
                    <Button onClick={() => saveCustomCss(draftCss())}>
                      Save CSS
                    </Button>
                  </div>
                  <Textarea
                    rows={16}
                    placeholder="Enter your own css here."
                    value={unwrap(customCss())}
                    onKeyDown={(e) => {
                      if (e.key === "Escape") e.currentTarget.blur();
                    }}
                    onInput={(e) => {
                      const val = e.currentTarget.value;
                      setDraftCss(val);
                      applyCustomCss(val);
                    }}
                  />

                  <NoctaliaHelp />
                </div>
              </div>
            </Match>

            {/* Hotkeys tab */}
            <Match when={activeTab() === "hotkeys"}>
              <div>
                <h1 class="text-2xl font-bold mb-4">Hotkeys</h1>

                <div class="max-w-xl mb-6">
                  <h2 class="text-lg font-medium mb-3 text-text">
                    Control Hotkeys
                  </h2>
                  <div class="grid grid-cols-1 gap-2">
                    <For each={CONTROL_ACTIONS}>
                      {(action) => {
                        const registered = () =>
                          hotkeys()?.find(
                            (hk) =>
                              hk.kind === "Control" && hk.context === action,
                          );

                        return (
                          <HotKeyItem
                            hotkey={
                              registered() ?? {
                                id: "",
                                binding: "Click to bind",
                                kind: "Control",
                                context: action,
                              }
                            }
                            disabled={!registered()}
                            onStartCapture={(hk) => setCapturingHotkey(hk)}
                          />
                        );
                      }}
                    </For>
                  </div>
                </div>

                <div class="max-w-xl">
                  <h2 class="text-lg font-medium mb-3 text-text">
                    Registered Sound Hotkeys
                  </h2>
                  <div class="grid grid-cols-1 gap-2">
                    <For
                      each={hotkeys()?.filter((hk) => hk.kind === "Sound")}
                      fallback={
                        <div class="text-sm text-subtext-1">
                          No hotkeys are registered yet. Use the sounds
                          dashboard page to add one!
                        </div>
                      }
                    >
                      {(hotkey) => (
                        <HotKeyItem
                          hotkey={hotkey}
                          disabled={false}
                          onStartCapture={(hk) => setCapturingHotkey(hk)}
                        />
                      )}
                    </For>
                  </div>
                </div>
              </div>
            </Match>

            {/* System tab */}
            <Match when={activeTab() === "system"}>
              <div class="flex flex-col gap-6">
                <h1 class="text-2xl font-bold">System Settings</h1>

                <SettingToggle
                  title="Auto Start"
                  description="Start the soundboard with system in the background."
                  checked={unwrap(autoStart()) ?? false}
                  onInput={(e) => setAutoStart(e.currentTarget.checked)}
                />

                <Button class="self-start" onClick={() => commands.clearAllCache()}>
                  Clear Cache
                </Button>
              </div>
            </Match>
          </Switch>
        </Transition>
      </div>
    </div>
  );
}
