import { createSignal, createMemo, createStore } from "solid-js";
import { commands } from "../../bindings";
import { PlaylistMode, SoundEntry } from "../types";

export const [soundState, setSoundState] = createStore({
  volume: 100,
  muted: false,
  speed: 1.0,
});
export const [micState, setMicState] = createStore({
  volume: 100,
  muted: false,
  pitch: 0,
  denoise: false,
});
export const [sounds, setSounds] = createStore<SoundEntry[]>([]);
export const [playlistMode, setPlaylistMode] =
  createSignal<PlaylistMode>("disabled");
export const paused = createMemo(() =>
  sounds.length > 0 && sounds.every(s => s.paused)
);

export async function initConfig() {
  // Specta rc.25 incorrectly binds get_volume's f32 return type as number | null,
  // which is not correct. so ! is used to ignore the null case
  const volume = Math.round((await commands.getVolume())! * 100);
  setSoundState((state) => { state.volume = volume; });
  const micVolume = Math.round((await commands.getMicVolume())! * 100);
  setMicState((state) => { state.volume = micVolume; });
  const micDenoise = await commands.getMicDenoise();
  setMicState((state) => { state.denoise = micDenoise; });
}
