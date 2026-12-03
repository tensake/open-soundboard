import { createSignal, createMemo } from "solid-js";
import { createRequest } from "./request";
import { SoundFile, TabKind, Tab } from "../bindings";
import { commands } from "../bindings";

// Flags
export const [noctaliaInstalled] = createRequest(() => commands.isNoctaliaInstalled());
export const [autoStart, { mutate: mutateAutoStart, refetch: refetchAutoStart }] =
  createRequest(() => commands.getAutostart());
export const [onboarded, { mutate: mutateOnboarded, refetch: refetchOnboarded }] =
  createRequest(() => commands.isOnboarded());
export const [normalization, { mutate: mutateNormalization, refetch: refetchNormalization }] =
  createRequest(() => commands.getNormalize());
export const [tabs, { refetch: refetchTabs }] = createRequest(commands.getTabs);
const [selectedTab, setCurrentTab] = createSignal<[Tab, SoundFile[]] | null>(null);
export { setCurrentTab };
export const currentTab = createMemo(() => selectedTab() ?? tabs()?.[0] ?? null);
export const currentTabPaths = createMemo(() =>
  currentTab()?.[1].map(f => f.path) ?? []
);
export const [customCss, { refetch: refetchCustomCss }] = createRequest(() =>
  commands.getCustomCss(),
);
export const [soundsConfig, { refetch: refetchSoundsConfig }] = createRequest(commands.getSoundsConfig);
export const favouriteSounds = createMemo(() => {
  const config = soundsConfig();
  if (!config) return [];

  return Object.keys(config).filter(key => config[key]?.tags?.includes("favourite"));
});

export function applyCustomCss(css: string) {
  const existing = document.getElementById("custom-css");
  if (existing) existing.remove();
  const style = document.createElement("style");
  style.id = "custom-css";
  style.textContent = css;
  document.head.appendChild(style);
}

export async function saveCustomCss(css: string) {
  applyCustomCss(css);
  await commands.saveCustomCss(css);
  refetchCustomCss();
}

export async function setAutoStart(value: boolean) {
  mutateAutoStart({ status: "ok", data: value });
  await commands.setAutostart(value);
}

export async function getAutoStart(): Promise<boolean> {
  let result = await commands.getAutostart();
  if (result.status === "error") throw result.error;
  return result.data;
}

export function isOnboarded(): Promise<boolean> {
  return commands.isOnboarded();
}

export async function onboard() {
  await commands.onboard();
  mutateOnboarded(true);
}

export async function setNormalization(n: boolean) {
  await commands.setNormalize(n);
  mutateNormalization(n);
}

export async function addTab(
  name: string,
  kind: TabKind,
  path: string | null,
) {
  await commands.addTab(name, kind, path);
  await refetchTabs();
}

export async function removeTab(id: string) {
  await commands.removeTab(id);
  await refetchTabs();
}

export async function moveTab(id: string, idx: number) {
  await commands.moveTab(id, idx);
  await refetchTabs();
}

export async function editTab(tab: Tab) {
  await commands.editTab(tab);
  await refetchTabs();
}
