import { For, Show, onSettled } from "solid-js";
import { Keyboard } from "@lucide/solid";
import {
  KEYBINDINGS,
  helpOpen,
  setHelpOpen,
  registerKeybindings,
} from "../../lib";

const CATEGORIES = [...new Set(KEYBINDINGS.map((k) => k.category))];
const SCROLL_STEP = 56;

export default function KeybindingsOverlay() {
  let scrollEl: HTMLDivElement | undefined;

  // Hotkeys
  onSettled(() =>
    registerKeybindings(
      {
        j: () => scrollEl?.scrollBy({ top: SCROLL_STEP, behavior: "smooth" }),
        k: () => scrollEl?.scrollBy({ top: -SCROLL_STEP, behavior: "smooth" }),
        ArrowDown: (e) => {
          e.preventDefault();
          scrollEl?.scrollBy({ top: SCROLL_STEP, behavior: "smooth" });
        },
        ArrowUp: (e) => {
          e.preventDefault();
          scrollEl?.scrollBy({ top: -SCROLL_STEP, behavior: "smooth" });
        },
        "g g": () => scrollEl?.scrollTo({ top: 0, behavior: "smooth" }),
        "Shift+G": () =>
          scrollEl?.scrollTo({ top: scrollEl.scrollHeight, behavior: "smooth" }),
      },
      { enabled: helpOpen, allowWhenHelpOpen: true, allowRepeat: true },
    ),
  );

  return (
    <Show when={helpOpen()}>
      <div
        class="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
        onClick={() => setHelpOpen(false)}
      >
        <div
          class="bg-surface-0 rounded-lg p-6 w-full max-w-xl max-h-[80vh] flex flex-col gap-4 shadow-xl"
          onClick={(e) => e.stopPropagation()}
        >
          <div class="flex items-center justify-between gap-2 shrink-0">
            <div class="flex items-center gap-2">
              <Keyboard class="w-5 h-5 text-blue" />
              <h2 class="text-text font-medium">Keybindings Help Menu</h2>
            </div>
            <p class="text-xs text-subtext-1">
              use j / k to scroll. Esc or ? to close this help menu
            </p>
          </div>

          <div
            ref={(el) => (scrollEl = el)}
            class="overflow-y-auto pr-2 flex flex-col gap-4"
          >
            <For each={CATEGORIES}>
              {(category) => (
                <div>
                  <h3 class="text-xs uppercase tracking-wide text-subtext-0 mb-1.5">
                    {category}
                  </h3>
                  <div class="flex flex-col divide-y divide-surface-1/40">
                    <For each={KEYBINDINGS.filter((k) => k.category === category)}>
                      {(item) => (
                        <div class="flex items-center justify-between gap-4 py-1.5 text-sm">
                          <span class="text-text">{item.description}</span>
                          <kbd class="px-2 py-0.5 text-xs rounded bg-mantle text-primary-400 font-mono shrink-0">
                            {item.keys}
                          </kbd>
                        </div>
                      )}
                    </For>
                  </div>
                </div>
              )}
            </For>
          </div>
        </div>
      </div>
    </Show>
  );
}
