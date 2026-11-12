import type { ModelModality } from "./generated/config";

const CHANNEL = "a4n-model-config-changed";
export const IMAGE_GENERATION_CONFIG_CHANGED_EVENT = "a4n:image-generation-config-changed";
let channel: BroadcastChannel | null = null;
let listening = false;

function publish(kind: unknown): void {
  if (kind === "image") window.dispatchEvent(new CustomEvent<Error | null>(IMAGE_GENERATION_CONFIG_CHANGED_EVENT, { detail: null }));
}
function ensureChannel(): void {
  if (typeof window === "undefined" || listening) return;
  listening = true;
  if ("BroadcastChannel" in window) {
    channel = new BroadcastChannel(CHANNEL);
    channel.onmessage = (event) => publish(event.data?.kind);
  }
  window.addEventListener("storage", (event) => {
    if (event.key === CHANNEL && event.newValue) {
      const message: unknown = JSON.parse(event.newValue);
      if (message && typeof message === "object" && "kind" in message) publish(message.kind);
    }
  });
}
export function publishModelConfigChange(kind: ModelModality): void {
  if (typeof window === "undefined") return;
  ensureChannel(); publish(kind);
  if (channel) channel.postMessage({ kind });
  else window.localStorage.setItem(CHANNEL, JSON.stringify({ kind, id: crypto.randomUUID() }));
}
export function subscribeImageGenerationConfigChanges(listener: (event: CustomEvent<Error | null>) => void): () => void {
  if (typeof window === "undefined") return () => undefined;
  ensureChannel();
  const handle: EventListener = (event) => listener(event as CustomEvent<Error | null>);
  window.addEventListener(IMAGE_GENERATION_CONFIG_CHANGED_EVENT, handle);
  return () => window.removeEventListener(IMAGE_GENERATION_CONFIG_CHANGED_EVENT, handle);
}
