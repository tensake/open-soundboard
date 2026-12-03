import { createSignal } from "solid-js";

/** Keep the last loaded value visible during refreshes, and ignore stale replies. */
export function createRequest<T>(load: () => Promise<T>) {
  const [value, setValue] = createSignal<T>();
  const [loading, setLoading] = createSignal(true);
  const [error, setError] = createSignal<unknown>();
  let generation = 0;

  async function fetchValue() {
    const request = ++generation;
    try {
      const result = await load();
      if (request === generation) setValue(() => result);
      return result;
    } catch (cause) {
      if (request === generation) setError(() => cause);
      console.error("Failed to load soundboard data", cause);
    } finally {
      if (request === generation) setLoading(false);
    }
  }

  const initial = fetchValue();

  function refetch() {
    setLoading(true);
    setError(undefined);
    return fetchValue();
  }

  function mutate(next: T) {
    generation++;
    setValue(() => next);
    setLoading(false);
    setError(undefined);
  }

  return [value, { initial, refetch, mutate, loading, error }] as const;
}
