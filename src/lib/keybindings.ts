import { createSignal } from "solid-js";
import { tinykeys, type KeybindingsMap } from "tinykeys";
import { commands } from "../bindings";
import { micState, setMicState, setSoundState, soundState } from "./sound/state";

export type KeybindingCategory =
  | "Navigation"
  | "Playback"
  | "Sound actions"
  | "Tabs & views"
  | "Active sounds"
  | "Audio & Settings"
  | "General";

export interface KeybindingMeta {
  keys: string;
  description: string;
  category: KeybindingCategory;
}

export const [helpOpen, setHelpOpen] = createSignal(false);
export const [hotkeyCaptureActive, setHotkeyCaptureActive] = createSignal(false);
export const [ytdlpOverlayOpen, setYtdlpOverlayOpen] = createSignal(false);
export const [dashboardFocus, setDashboardFocus] = createSignal<"sounds" | "playing">("sounds");
export const [tabRenameRequest, setTabRenameRequest] = createSignal(0);

export const cycleIndex = (current: number, delta: number, length: number): number =>
  length === 0 ? 0 : (current + delta + length) % length;

export const clamp = (value: number, min: number, max: number): number =>
  Math.min(max, Math.max(min, value));

export function adjustMasterVolume(delta: number) {
  const next = clamp(soundState.volume + delta, 0, 100);
  setSoundState((state) => { state.volume = next; });
  commands.setGeneralVolume(next / 100);
}

export function adjustMicVolume(delta: number) {
  const next = clamp(micState.volume + delta, 0, 300);
  setMicState((state) => {
    state.volume = next;
    state.muted = false;
  });
  commands.setMicVolume(next / 100);
}

export function isEditableTarget(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLElement &&
    (target.isContentEditable || target.matches("input,select,textarea"))
  );
}

export function registerKeybindings(
  map: KeybindingsMap,
  options?: {
    enabled?: () => boolean;
    allowWhenHelpOpen?: boolean;
    allowRepeat?: boolean;
  },
): () => void {
  const ignore = (event: KeyboardEvent) => {
    if (event.isComposing) return true;
    if (!options?.allowRepeat && event.repeat) return true;
    if (hotkeyCaptureActive()) return true;
    if (ytdlpOverlayOpen()) return true;
    if (isEditableTarget(event.target)) return true;
    if (helpOpen() && !options?.allowWhenHelpOpen) return true;
    if (options?.enabled && !options.enabled()) return true;
    return false;
  };

  return tinykeys(window, map, { ignore });
}

export function createListNav<T>(
  items: () => readonly T[],
  getKey: (item: T) => string,
) {
  const [selectedKey, setSelectedKey] = createSignal<string | null>(null);
  const refs = new Map<string, HTMLElement>();

  const setRef = (key: string) => (el: HTMLElement | undefined) => {
    if (el) refs.set(key, el);
    else refs.delete(key);
  };

  const selected = (): T | undefined => {
    const key = selectedKey();
    return key == null ? undefined : items().find((item) => getKey(item) === key);
  };

  const selectIndex = (idx: number) => {
    const list = items();
    if (!list.length) return;
    const key = getKey(list[cycleIndex(idx, 0, list.length)]);
    setSelectedKey(key);
    refs.get(key)?.scrollIntoView({ block: "nearest" });
  };

  const move = (delta: number) => {
    const list = items();
    if (!list.length) return;
    const idx = list.findIndex((item) => getKey(item) === selectedKey());
    selectIndex(idx === -1 ? (delta > 0 ? 0 : list.length - 1) : idx + delta);
  };

  const selectByKey = (key: string | null) => {
    setSelectedKey(key);
  };

  return { selectedKey, selected, setRef, selectIndex, move, selectByKey };
}

export const KEYBINDINGS: KeybindingMeta[] = [
  // Navigation
  { keys: "j / ↓", description: "Select next sound", category: "Navigation" },
  { keys: "k / ↑", description: "Select previous sound", category: "Navigation" },
  { keys: "gg / G", description: "Jump to first / last sound", category: "Navigation" },
  { keys: "/", description: "Focus search input", category: "Navigation" },
  { keys: "Tab", description: "Switch between sounds list & active sounds", category: "Navigation" },

  // Playback
  { keys: "Enter", description: "Play selected sound", category: "Playback" },
  { keys: "Space", description: "Pause / resume all sounds", category: "Playback" },
  { keys: "s", description: "Stop selected sound", category: "Playback" },
  { keys: "Shift+S", description: "Stop all sounds", category: "Playback" },
  { keys: "m", description: "Toggle microphone mute", category: "Playback" },
  { keys: "r", description: "Cycle playlist mode", category: "Playback" },
  { keys: "- / =", description: "Master volume down / up (±5%)", category: "Playback" },
  { keys: "_ / +", description: "Microphone volume down / up (±5%)", category: "Playback" },

  // Sound actions
  { keys: "f", description: "Toggle favourite", category: "Sound actions" },
  { keys: "p", description: "Toggle pin", category: "Sound actions" },
  { keys: "b", description: "Bind / unbind hotkey", category: "Sound actions" },
  { keys: "x", description: "Remove from user tab", category: "Sound actions" },
  { keys: "o", description: "Cycle sort order", category: "Sound actions" },

  // Tabs & views
  { keys: "h / l", description: "Previous / next soundboard tab", category: "Tabs & views" },
  { keys: "t 1–9", description: "Jump to soundboard tab 1–9", category: "Tabs & views" },
  { keys: "t a", description: "Add new user tab", category: "Tabs & views" },
  { keys: "t d", description: "Add new directory tab", category: "Tabs & views" },
  { keys: "t e", description: "Rename current tab", category: "Tabs & views" },
  { keys: "t x", description: "Close current tab", category: "Tabs & views" },
  { keys: "Shift+J / K", description: "Next / previous app tab", category: "Tabs & views" },

  // Active sounds bar
  { keys: "j / k", description: "Select active sound", category: "Active sounds" },
  { keys: "Enter / Space", description: "Pause / resume selected active sound", category: "Active sounds" },
  { keys: "s", description: "Stop selected active sound", category: "Active sounds" },
  { keys: "h / l", description: "Seek selected sound -5s / +5s", category: "Active sounds" },
  { keys: "r", description: "Cycle selected sound playlist mode", category: "Active sounds" },

  // Audio & Settings
  { keys: "j / k", description: "Move between apps / controls", category: "Audio & Settings" },
  { keys: "Enter", description: "Toggle forward / control or focus input", category: "Audio & Settings" },
  { keys: "h / l", description: "Adjust app volume / slider", category: "Audio & Settings" },
  { keys: "Tab / Shift+Tab", description: "Next / previous settings tab", category: "Audio & Settings" },

  // General
  { keys: "?", description: "Toggle this help menu", category: "General" },
  { keys: "Esc", description: "Close overlay / clear search / unfocus", category: "General" },
];
