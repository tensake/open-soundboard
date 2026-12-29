import { createEffect, createSignal, onSettled } from "solid-js";
import { createRequest } from "../../../../lib/request";
import { open } from "@tauri-apps/plugin-dialog";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type { PhysicalPosition } from "@tauri-apps/api/dpi";
import {
  tabs,
  refetchHotkeys,
  registerHotkey,
  unregisterHotkey,
  findHotkeyForSound,
  playSoundTabMode,
  currentTab,
  setCurrentTab,
  favouriteSounds,
  refetchSoundsConfig,
  soundsConfig,
  addTab,
  removeTab,
  editTab,
  unwrap,
  ALLOWED_AUDIO_EXT,
} from "../../../../lib";
import { commands, HotKeyEntry, SoundConfig } from "../../../../bindings";
import { SortOrder } from "../../../../lib";

export function useDashboard() {
  const [searchQuery, setSearchQuery] = createSignal<string | null>(null);
  const [sortOrder, setSortOrder] = createSignal<SortOrder>("Default");
  const [capturingFor, setCapturingFor] = createSignal<string | null>(null);
  const [isDraggingOver, setIsDraggingOver] = createSignal(false);
  const [soundsHistory, { refetch: refetchSoundsHistory }] = createRequest(commands.getSoundsHistory);
  let listEl: HTMLDivElement | undefined;
  const setListEl = (el: HTMLDivElement) => {
    listEl = el;
  };

  const isOverList = (pos: PhysicalPosition) => {
    if (!listEl) return false;
    const tab = currentTab()?.[0];
    if (!tab || tab.kind === "favourite") return false;

    const rect = listEl.getBoundingClientRect();
    const scale = window.devicePixelRatio || 1;
    const x = pos.x / scale;
    const y = pos.y / scale;
    return x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;
  };

  const addPathsToCurrentTab = async (paths: string[]) => {
    const tab = currentTab()?.[0];
    if (!tab) return;

    const valid = paths.filter((f) => {
      const name = f.split(/[\\/]/).pop() ?? "";
      const dot = name.lastIndexOf(".");
      if (dot <= 0) return false;
      const ext = name.slice(dot + 1).toLowerCase();
      return ALLOWED_AUDIO_EXT.has(ext);
    });
    if (!valid.length) return;

    if (tab.kind === "user") {
      const existing = new Set(tab.sounds ?? []);
      const deduped = valid.filter((f) => !existing.has(f));
      if (!deduped.length) return;
      await editTab({ ...tab, sounds: [...(tab.sounds ?? []), ...deduped] });
    } else if (tab.kind === "directory") {
      const res = await commands.copySoundsToTab(tab.id, valid);
      if (res.status === "error") {
        console.error("Failed to copy sounds to tab:", res.error);
        return;
      }
      if (!res.data.length) return;
    } else {
      return;
    }

    const updated = await commands.getTab(tab.id);
    if (updated && currentTab()?.[0].id === tab.id) {
      setCurrentTab(updated);
    }
  };

  // Refresh current tab every 2 seconds
  onSettled(() => {
    const interval = setInterval(async () => {
      const active = currentTab();
      if (active) {
        const newTab = await commands.getTab(active[0].id);
        if (newTab && (newTab[1].length !== active[1].length
          || newTab[1].some((sound, i) => sound.path !== active[1][i]?.path))
        ) {
          setCurrentTab(newTab);
        }
      }
    }, 2000);
    return () => clearInterval(interval);
  });

  // Listen for native file drops over the sounds list while the dashboard is mounted
  onSettled(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;

    getCurrentWebview()
      .onDragDropEvent((event) => {
        const { payload } = event;
        if (payload.type === "enter" || payload.type === "over") {
          setIsDraggingOver(isOverList(payload.position));
        } else if (payload.type === "drop") {
          const over = isOverList(payload.position);
          setIsDraggingOver(false);
          if (over) void addPathsToCurrentTab(payload.paths);
        } else {
          setIsDraggingOver(false);
        }
      })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch((err) => {
        console.error("Failed to register drag-drop listener:", err);
      });

    return () => {
      disposed = true;
      unlisten?.();
    };
  });

  const getSoundCfg = (path: string): SoundConfig | null =>
    soundsConfig()?.[path] ?? null;

  const filteredSounds = () => {
    const all = currentTab()?.[1] ?? [];
    const q = searchQuery()?.toLowerCase();
    return q
      ? all.filter((s) => s.path.split(/[\\/]/).pop()!.toLowerCase().includes(q))
      : all;
  };

  async function syncFavouriteTab(allTabs: NonNullable<ReturnType<typeof tabs>>, hasFavourites: boolean) {
    const favTab = allTabs.find(([t]) => t.kind === "favourite");

    if (hasFavourites && !favTab) {
      await addTab("Favourites", "favourite", null);
    } else if (!hasFavourites && favTab) {
      await removeTab(favTab[0].id);
      if (currentTab()?.[0].kind === "favourite") {
        setCurrentTab(allTabs.find(([t]) => t.kind !== "favourite") ?? null);
      }
    }
  }

  createEffect(
    () => [tabs(), soundsConfig(), favouriteSounds().length > 0] as const,
    ([allTabs, config, hasFavourites]) => {
      if (allTabs && config) void syncFavouriteTab(allTabs, hasFavourites);
    },
  );

  const sortedSounds = () => {
    const tabId = currentTab()?.[0].id;
    const all = filteredSounds();
    const pinned = tabId ? all.filter(s => soundsConfig()?.[s.path]?.pins.includes(tabId)) : [];
    const unpinned = tabId ? all.filter(s => !soundsConfig()?.[s.path]?.pins.includes(tabId)) : all;
    const sortFn = (a: typeof all[0], b: typeof all[0]) => {
      switch (sortOrder()) {
        case "Size": return b.size - a.size;
        case "Date": return new Date(b.datetime).getTime() - new Date(a.datetime).getTime();
        case "Duration": return b.duration - a.duration;
        default: return 0;
      }
    };
    return [...pinned.sort(sortFn), ...unpinned.sort(sortFn)];
  };

  const soundInHistory = (path: string) =>
    unwrap(soundsHistory())?.includes(path) ?? false;

  const handleAddTab = async () => {
    const selected = await open({ directory: true, multiple: false });
    if (!selected) return;
    const name = selected.split(/[\\/]/).pop() ?? selected;
    await addTab(name, "directory", selected);
  };

  const handleAddUserTab = async () => {
    const name = `tab ${(tabs()?.length ?? 0) + 1}`;
    await addTab(name, "user", null);
  };

  const handleCapture = async (binding: string) => {
    const path = capturingFor();
    if (!path) return;
    const hk: HotKeyEntry = {
      id: crypto.randomUUID(),
      binding,
      kind: "Sound",
      context: path,
    };
    await registerHotkey(hk);
    refetchHotkeys();
    setCapturingFor(null);
  };

  const handleUnregister = async (e: MouseEvent, path: string) => {
    e.stopPropagation();
    const hk = findHotkeyForSound(path);
    if (!hk) return;
    await unregisterHotkey(hk.id);
    refetchHotkeys();
  };

  const handlePlay = async (path: string) => {
    await playSoundTabMode(path);
    await refetchSoundsHistory();
  };

  const handleToggleTag = async (path: string, tag: string) => {
    const existing = getSoundCfg(path) ?? { tags: [], pins: [] };
    const hasTag = existing.tags.includes(tag);
    const updated: SoundConfig = {
      ...existing,
      tags: hasTag ? existing.tags.filter(t => t !== tag) : [...existing.tags, tag],
    };
    await commands.setSoundConfig(path, updated);
    await refetchSoundsConfig();
  };

  const handleTogglePin = async (path: string) => {
    const tabId = currentTab()?.[0].id;
    if (!tabId) return;
    const existing = getSoundCfg(path) ?? { tags: [], pins: [] };
    const isPinned = existing.pins.includes(tabId);
    const updated: SoundConfig = {
      ...existing,
      pins: isPinned ? existing.pins.filter(id => id !== tabId) : [...existing.pins, tabId],
    };
    await commands.setSoundConfig(path, updated);
    await refetchSoundsConfig();
  };

  const handleRemoveFromTab = async (path: string) => {
    const tab = currentTab()?.[0];
    if (!tab || tab.kind !== "user") return;
    await editTab({ ...tab, sounds: tab.sounds.filter(s => s !== path) });
    const updated = await commands.getTab(tab.id);
    if (updated) setCurrentTab(updated);
  };

  const handleAddSounds = async () => {
    const tab = currentTab()?.[0];
    if (!tab || tab.kind !== "user") return;
    const selected = await open({
      multiple: true,
      filters: [{ name: "Audio", extensions: [...ALLOWED_AUDIO_EXT.values()] }],
    });
    if (!selected) return;
    const files = Array.isArray(selected) ? selected : [selected];
    await addPathsToCurrentTab(files);
  };

  return {
    searchQuery, setSearchQuery,
    sortOrder, setSortOrder,
    capturingFor, setCapturingFor,
    isDraggingOver,
    setListEl,
    soundsConfig,
    filteredSounds,
    sortedSounds,
    soundInHistory,
    getSoundCfg,
    handleAddTab,
    handleAddUserTab,
    handleCapture,
    handleUnregister,
    handlePlay,
    handleToggleTag,
    handleTogglePin,
    handleRemoveFromTab,
    handleAddSounds,
  };
}
