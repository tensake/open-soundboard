import { SoundEntry, PlaylistMode } from "../types";
import { showNotification } from "../notifications";
import { commands } from "../../bindings";
import {
  playlistMode,
  sounds,
  setSounds,
  setSoundState,
  setMicState,
  soundState,
} from "./state";
import { handleSoundFinished } from "./playlist";

let progressInterval: ReturnType<typeof setInterval> | null = null;
let polling = false;

export function registerSound(
  id: number,
  path: string,
  mode: PlaylistMode = "disabled",
  speed: number = 1.0,
) {
  setSounds((entries) => {
    const existing = entries.findIndex((entry) => entry.path === path);
    if (existing === -1) {
      entries.push({ ids: [id], path, current: 0, total: 0, paused: false, playlistMode: mode, speed });
      return;
    }

    const [entry] = entries.splice(existing, 1);
    entry.ids.push(id);
    entry.current = 0;
    entry.paused = false;
    entry.playlistMode = mode;
    entry.speed = speed;
    entries.push(entry);
  });
}

export function removeSound(path: string) {
  setSounds((entries) => {
    const i = entries.findIndex((entry) => entry.path === path);
    if (i !== -1) entries.splice(i, 1);
  });
}

export function handlePauseResume(entry: SoundEntry) {
  const i = sounds.findIndex((s) => s.path === entry.path);
  if (i === -1) return;

  entry.ids.forEach((id) => (entry.paused ? commands.resumeSound(id) : commands.pauseSound(id)));
  setSounds((entries) => { entries[i].paused = !entry.paused; });
}

export function handleStop(entry: SoundEntry) {
  entry.ids.forEach((id) => commands.stopSound(id));
  removeSound(entry.path);
}

// Seek sound to a specific position (updates only latest id)
export function handleSeekCommit(entry: SoundEntry, value: number) {
  const latestId = entry.ids[entry.ids.length - 1];
  commands.seekSound(latestId, value);
  const i = sounds.findIndex((s) => s.path === entry.path);
  if (i !== -1) setSounds((entries) => { entries[i].current = value; });
}

export function startProgressPolling() {
  if (progressInterval) return;
  progressInterval = setInterval(async () => {
    if (!sounds.length || polling) return;
    polling = true;
    try {
      // Get snapshot of all sounds in async before processing
      const snapshots = await Promise.all(
        sounds.map(async (s) => ({
          path: s.path,
          playlistMode: s.playlistMode,
          progresses: await Promise.all(s.ids.map((id) => commands.getProgress(id))),
          ids: s.ids,
        }))
      );

      // Process synchronously each sound snapshot while they cant be changed
      for (const { path, playlistMode, progresses, ids } of snapshots) {
        const activeIds = ids.filter((_: number, j: number) => !!progresses[j]);
        const i = sounds.findIndex((s) => s.path === path);
        if (i === -1) continue;

        // Handle sounds for path finished
        if (activeIds.length === 0) {
          if (playlistMode !== "disabled") handleSoundFinished(path, playlistMode);
          removeSound(path);
        } else {
          // Update progress for active ids
          const latestProgress = progresses[ids.indexOf(activeIds[activeIds.length - 1])];
          setSounds((entries) => {
            const entry = entries.find((entry) => entry.path === path);
            if (!entry) return;
            entry.ids = activeIds;
            entry.current = latestProgress!.current;
            entry.total = latestProgress!.total;
          });
        }
      }
    } finally {
      polling = false;
    }
  }, 100);
}

export function stopProgressPolling() {
  if (progressInterval) clearInterval(progressInterval);
  progressInterval = null;
}

export async function playSoundTagged(path: string, mode: PlaylistMode) {
  try {
    const result = await commands.playSound(path, soundState.volume / 100, soundState.speed);
    if (result.status === "error") return;

    registerSound(result.data, path, mode, soundState.speed);
  } catch (e) {
    console.error(e);
    showNotification("Error while playing sound file", String(e));
  }
}

export async function playSoundTabMode(path: string) {
  return playSoundTagged(path, playlistMode());
}
export async function playSound(path: string) {
  return playSoundTagged(path, "disabled");
}

export const setAllSoundPlaybackSpeed = async (speed: number) => {
  setSoundState((state) => { state.speed = speed; });
  await Promise.all(
    sounds.flatMap((sound) =>
      sound.ids.map((id) => commands.setPlaybackSpeed(id, speed)))
  );
  setSounds((entries) => { entries.forEach((entry) => { entry.speed = speed; }); });
};

export function handleVolumeSlider(e: Event) {
  const value = parseFloat((e.currentTarget as HTMLInputElement).value);
  setSoundState((state) => { state.volume = value; });
  commands.setGeneralVolume(value / 100);
}

export function handleSpeedSlider(e: Event) {
  const value = parseFloat((e.currentTarget as HTMLInputElement).value);
  setAllSoundPlaybackSpeed(value);
}

export function handleMicVolumeSlider(e: Event) {
  const value = parseFloat((e.currentTarget as HTMLInputElement).value);
  setMicState((state) => {
    state.volume = value;
    state.muted = false;
  });
  commands.setMicVolume(value / 100);
}

export function handleMicPitchSlider(e: Event) {
  const value = Number((e.currentTarget as HTMLInputElement).value);
  setMicState((state) => {
    state.pitch = value;
  });
  commands.setMicPitch(value);
}

export function handleMicDenoiseToggle(e: Event) {
  const enabled = (e.currentTarget as HTMLInputElement).checked;
  setMicState((state) => {
    state.denoise = enabled;
  });
  commands.setMicDenoise(enabled);
}
