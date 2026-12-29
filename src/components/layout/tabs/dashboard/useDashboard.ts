import { createEffect, createSignal, onCleanup, onSettled } from "solid-js";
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
  refetchTabs,
  editTab,
  unwrap,
  ALLOWED_AUDIO_EXT,
  SORT_ORDER,
  SortOrder,
  sounds,
  handleStop,
  nextPlaylistMode,
  cycleIndex,
  createListNav,
  registerKeybindings,
  dashboardFocus,
  setDashboardFocus,
  setHotkeyCaptureActive,
  setYtdlpOverlayOpen,
  setTabRenameRequest,
} from "../../../../lib";
import { commands, events, HotKeyEntry, SoundConfig, UrlDownloadItem } from "../../../../bindings";
import { setAlerts } from "../../../../lib/alert";
import type { YtdlpModalState } from "../../../overlays/ytdlpOverlay";

export interface PendingDownload {
  url: string;
  title: string;
  tabId: string;
  percent: number;
  status: string;
}

export function useDashboard() {
  const [searchQuery, setSearchQuery] = createSignal<string | null>(null);
  const [sortOrder, setSortOrder] = createSignal<SortOrder>("Default");
  const [capturingFor, setCapturingFor] = createSignal<string | null>(null);
  const [isDraggingOver, setIsDraggingOver] = createSignal(false);
  const [ytdlpState, setYtdlpState] = createSignal<YtdlpModalState>({ phase: "closed" });
  const [pendingDownloads, setPendingDownloads] = createSignal<PendingDownload[]>([]);
  const [soundsHistory, { refetch: refetchSoundsHistory }] = createRequest(commands.getSoundsHistory);
  let listEl: HTMLDivElement | undefined;
  let searchInputEl: HTMLInputElement | undefined;
  let lastMouse = { x: -1, y: -1 };
  let selectedByMouse = false;
  const setListEl = (el: HTMLDivElement) => {
    listEl = el;
  };
  const setSearchInputEl = (el: HTMLInputElement) => {
    searchInputEl = el;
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

  const soundNav = createListNav(sortedSounds, (s) => s.path);

  const selectSoundOnMouseMove = (path: string, e: MouseEvent) => {
    if (e.clientX === lastMouse.x && e.clientY === lastMouse.y) return;
    lastMouse = { x: e.clientX, y: e.clientY };
    selectedByMouse = true;
    soundNav.selectByKey(path);
  };

  const clearMouseSoundSelection = () => {
    if (!selectedByMouse) return;
    selectedByMouse = false;
    soundNav.selectByKey(null);
  };

  createEffect(capturingFor, (path) => {
    setHotkeyCaptureActive(path !== null);
  });
  createEffect(
    () => ytdlpState().phase,
    (phase) => { setYtdlpOverlayOpen(phase !== "closed"); },
  );
  onCleanup(() => {
    setHotkeyCaptureActive(false);
    setYtdlpOverlayOpen(false);
    setDashboardFocus("sounds");
  });

  onSettled(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;

    events.ytdlpProgressEvent
      .listen((e) => {
        const p = e.payload;
        setPendingDownloads((prev) =>
          prev.map((d) =>
            d.url === p.url
              ? { ...d, percent: p.percent ?? d.percent, status: p.status }
              : d,
          ),
        );
      })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      });

    return () => {
      disposed = true;
      unlisten?.();
    };
  });

  const closeYtdlpOverlay = () => {
    setYtdlpState({ phase: "closed" });
  };

  const handleOpenUrl = async (url: string) => {
    const tab = currentTab()?.[0];
    if (!tab) return;
    setYtdlpState({ phase: "loading", url });

    const res = await commands.probeUrl(url);
    if (ytdlpState().phase !== "loading") return;
    if (res.status === "error") {
      setYtdlpState({ phase: "error", message: res.error });
      return;
    }

    const destination =
      tab.kind === "directory" && tab.path
        ? tab.path
        : await commands.getDownloadsDir();
    setYtdlpState({ phase: "ready", result: res.data, destination });
  };

  const tabPendingDownloads = () => {
    const tabId = currentTab()?.[0].id;
    return tabId ? pendingDownloads().filter((d) => d.tabId === tabId) : [];
  };

  const handleConfirmDownload = async (items: UrlDownloadItem[]) => {
    const tab = currentTab()?.[0];
    if (!tab || !items.length) return;

    const urls = new Set(items.map((i) => i.url));
    setPendingDownloads((prev) => [
      ...items.map((i) => ({
        url: i.url,
        title: i.title,
        tabId: tab.id,
        percent: 0,
        status: "Queued",
      })),
      ...prev.filter((d) => !urls.has(d.url)),
    ]);
    setSearchQuery(null);
    setYtdlpState({ phase: "closed" });

    const res = await commands.downloadFromUrl(tab.id, items);
    setPendingDownloads((prev) => prev.filter((d) => !urls.has(d.url)));

    if (res.status === "error") {
      setAlerts((prev) => [
        ...prev,
        { kind: "Error", title: "Download failed", message: res.error },
      ]);
      return;
    }

    if (tab.kind === "favourite") {
      await refetchSoundsConfig();
    }
    const updated = await commands.getTab(tab.id);
    if (updated && currentTab()?.[0].id === tab.id) {
      setCurrentTab(updated);
    }
  };

  const jumpToTab = (idx: number) => {
    const all = tabs();
    if (!all || idx < 0 || idx >= all.length) return;
    setCurrentTab(all[idx]);
    setSearchQuery(null);
    soundNav.selectByKey(null);
  };

  const cycleTab = (delta: number) => {
    const all = tabs();
    if (!all?.length) return;
    const idx = all.findIndex(([t]) => t.id === currentTab()?.[0].id);
    jumpToTab(cycleIndex(idx === -1 ? 0 : idx, delta, all.length));
  };

  const handleCloseCurrentTab = async () => {
    const tab = currentTab()?.[0];
    if (!tab || tab.kind === "favourite") return;
    await removeTab(tab.id);
    await refetchTabs();
    setCurrentTab(null);
    setSearchQuery(null);
    soundNav.selectByKey(null);
  };

  const handleToggleHotkey = async (path: string) => {
    const existing = findHotkeyForSound(path);
    if (existing) {
      await unregisterHotkey(existing.id);
      refetchHotkeys();
    } else {
      setCapturingFor(path);
    }
  };

  // Hotkeys
  onSettled(() => {
    const inSounds = () => dashboardFocus() === "sounds";
    const withSelected = (fn: (path: string) => void | Promise<void>) => () => {
      const path = soundNav.selectedKey();
      if (path) void fn(path);
    };

    const tabJumps: Record<string, () => void> = {};
    for (let i = 1; i <= 9; i++) tabJumps[`t ${i}`] = () => jumpToTab(i - 1);

    const unbindNav = registerKeybindings(
      {
        j: () => { selectedByMouse = false; soundNav.move(1); },
        k: () => { selectedByMouse = false; soundNav.move(-1); },
        ArrowDown: (e) => { e.preventDefault(); selectedByMouse = false; soundNav.move(1); },
        ArrowUp: (e) => { e.preventDefault(); selectedByMouse = false; soundNav.move(-1); },
        "g g": () => { selectedByMouse = false; soundNav.selectIndex(0); },
        "Shift+G": () => { selectedByMouse = false; soundNav.selectIndex(-1); },
      },
      { enabled: inSounds, allowRepeat: true },
    );

    const unbindActions = registerKeybindings(
      {
        h: () => cycleTab(-1),
        l: () => cycleTab(1),
        "/": (e) => { e.preventDefault(); searchInputEl?.focus(); },
        Enter: withSelected((p) => handlePlay(p)),
        s: withSelected((p) => {
          const entry = sounds.find((x) => x.path === p);
          if (entry) handleStop(entry);
        }),
        f: withSelected((p) => handleToggleTag(p, "favourite")),
        p: withSelected((p) => handleTogglePin(p)),
        b: withSelected((p) => handleToggleHotkey(p)),
        x: withSelected((p) => handleRemoveFromTab(p)),
        r: () => nextPlaylistMode(),
        o: () =>
          setSortOrder((cur) =>
            SORT_ORDER[cycleIndex(SORT_ORDER.indexOf(cur), 1, SORT_ORDER.length)] as SortOrder,
          ),
        ...tabJumps,
        "t a": () => void handleAddUserTab(),
        "t d": () => void handleAddTab(),
        "t e": () => setTabRenameRequest((n) => n + 1),
        "t x": () => void handleCloseCurrentTab(),
        Escape: () => soundNav.selectByKey(null),
      },
      { enabled: inSounds },
    );

    const unbindFocus = registerKeybindings({
      Tab: (e) => {
        if (!sounds.length && dashboardFocus() === "sounds") return;
        e.preventDefault();
        setDashboardFocus((f) => (f === "sounds" ? "playing" : "sounds"));
      },
    });

    return () => {
      unbindNav();
      unbindActions();
      unbindFocus();
    };
  });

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
    ytdlpState,
    tabPendingDownloads,
    handleOpenUrl,
    handleConfirmDownload,
    closeYtdlpOverlay,
    setListEl,
    setSearchInputEl,
    soundNav,
    selectSoundOnMouseMove,
    clearMouseSoundSelection,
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
