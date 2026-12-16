import { getProjectHomeEntryRoute, type HomeEntryProject } from "./projectRouting";

const prefetchedKeys = new Set<string>();
const inflightKeys = new Set<string>();
const HOVER_PREFETCH_DELAY_MS = 220;

const lowPowerMode = (): boolean => {
  if (typeof navigator === "undefined") return false;
  const nav = navigator as Navigator & {
    connection?: { saveData?: boolean; effectiveType?: string };
    hardwareConcurrency?: number;
  };
  if (nav.connection?.saveData) return true;
  const effectiveType = String(nav.connection?.effectiveType || "").toLowerCase();
  if (effectiveType.includes("2g") || effectiveType.includes("3g")) return true;
  const cores = Number(nav.hardwareConcurrency || 0);
  return Number.isFinite(cores) && cores > 0 && cores <= 4;
};

const canPrefetch = (): boolean => {
  if (typeof window === "undefined") return false;
  if (document.visibilityState !== "visible") return false;
  return !lowPowerMode();
};

const runPrefetch = (key: string, load: () => Promise<unknown>): void => {
  if (!canPrefetch()) return;
  if (prefetchedKeys.has(key) || inflightKeys.has(key) || inflightKeys.size >= 1) return;

  inflightKeys.add(key);
  void load()
    .then(() => prefetchedKeys.add(key))
    .catch(() => undefined)
    .finally(() => inflightKeys.delete(key));
};

const resolveProjectPrefetchTarget = (
  project: HomeEntryProject,
): { key: string; load: () => Promise<unknown> } | null => {
  const route = getProjectHomeEntryRoute(project);
  if (route.startsWith("/write/")) {
    return { key: "page:writing-desk", load: () => import("../pages/WritingDesk") };
  }
  return route.startsWith("/novel/")
    ? { key: "page:novel-detail", load: () => import("../pages/NovelDetail") }
    : null;
};

export const prefetchProjectRouteByStatus = (
  project: HomeEntryProject,
  opts: { immediate?: boolean; delayMs?: number } = {},
): (() => void) => {
  if (typeof window === "undefined") return () => {};
  const target = resolveProjectPrefetchTarget(project);
  if (!target) return () => {};
  const { immediate = false, delayMs = HOVER_PREFETCH_DELAY_MS } = opts;

  if (immediate) {
    runPrefetch(target.key, target.load);
    return () => {};
  }

  let cancelled = false;
  const timerId = window.setTimeout(() => {
    if (!cancelled) runPrefetch(target.key, target.load);
  }, Math.max(0, delayMs));

  return () => {
    cancelled = true;
    window.clearTimeout(timerId);
  };
};
