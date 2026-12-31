import { createSignal, createStore } from "solid-js";
import { ForwardedApp } from "./types";
import { commands, AudioApp } from "../bindings";
import { unwrap, unwrapOrThrow } from "./utils";

export const [audioApps, setAudioApps] = createSignal<AudioApp[]>([]);
export const [forwardedApps, setForwardedApps] = createStore<ForwardedApp[]>([]);

export async function refreshAudioApps(): Promise<AudioApp[]> {
  const apps = unwrap(await commands.getAudioApps()) ?? [];
  setAudioApps(apps);
  return apps;
}

export async function forwardApp(app: AudioApp): Promise<number> {
  const id = unwrapOrThrow(await commands.forwardApp(app.id));
  setForwardedApps((apps) => {
    apps.push({
      id,
      pid: app.id,
      name: app.name,
      icon: app.icon ?? null,
      volume: 1,
      paused: false,
    });
  });
  return id;
}

export async function stopForward(id: number): Promise<void> {
  unwrapOrThrow(await commands.stopForward(id));
  setForwardedApps((apps) => {
    const i = apps.findIndex((app) => app.id === id);
    if (i !== -1) apps.splice(i, 1);
  });
}

export async function setForwardVolume(id: number, volume: number): Promise<void> {
  unwrapOrThrow(await commands.setForwardVolume(id, volume));
  setForwardedApps((apps) => {
    const app = apps.find((entry) => entry.id === id);
    if (app) app.volume = volume;
  });
}
