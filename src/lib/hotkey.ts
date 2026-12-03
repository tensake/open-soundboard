import { createRequest } from "./request";
import {
  setSounds,
  paused,
  soundState,
  micState,
  setSoundState,
  setMicState,
} from "./sound";
import { commands, HotKeyEntry } from "../bindings";
import { ControlAction } from "./types";

export const controlActions: Record<ControlAction, () => void | Promise<void>> =
  {
    Mute: () => {
      const nowMuted = !soundState.muted;
      setSoundState((state) => { state.muted = nowMuted; });
      commands.setGeneralVolume(nowMuted ? 0 : soundState.volume / 100);
    },
    MicMute: () => {
      const nowMuted = !micState.muted;
      setMicState((state) => { state.muted = nowMuted; });
      commands.setMicVolume(nowMuted ? 0 : micState.volume / 100);
    },
    StopAll: () => {
      commands.stopAllSounds();
      setSounds((entries) => { entries.length = 0; });
    },
    PauseResumeAll: async () => {
      const ids = await commands.getActiveSounds();
      const newPaused = !paused();

      if (newPaused) {
        ids.forEach((id) => commands.pauseSound(id));
      } else {
        ids.forEach((id) => commands.resumeSound(id));
      }

      setSounds((entries) => {
        entries.forEach((entry) => { entry.paused = newPaused; });
      });
    },
  };

export const [hotkeys, { initial: initialHotkeys, refetch: refetchHotkeys }] =
  createRequest(commands.getHotkeys);

export async function registerHotkey(entry: HotKeyEntry) {
  await commands.registerHotkey(entry);
  refetchHotkeys();
}

export async function unregisterHotkey(id: string) {
  await commands.unregisterHotkey(id);
  refetchHotkeys();
}

export function findHotkeyForSound(path: string) {
  return hotkeys()?.find((hk) => hk.context === path);
}
