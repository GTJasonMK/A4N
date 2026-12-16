import { createElement, lazy, useEffect, useLayoutEffect, type ComponentType } from "react";
import { create } from "zustand";
import { authenticatedWebFetch, extractErrorMessage } from "../api";
import { CAPABILITY_MODULES_CHANGED_EVENT } from "../api/package";
import { isDesktopTauriRuntime, isTauriRuntime, runtimeInvoke, shouldUseHttpBackend } from "../api/runtime";
import { version as runtimeVersion } from "./sharedRuntimeModules.json";

interface CapabilityModule {
  packageId: string;
  moduleId: string;
  manifestSha256: string;
  routes: string[];
  settingsTab?: string;
  Component: ComponentType;
}

interface FrontendModuleManifestItem {
  package_id: string;
  module_id: string;
  manifest_sha256: string;
  routes: string[];
  settings_tab?: string;
}

interface CapabilityModulesState {
  modules: CapabilityModule[];
  loading: boolean;
  error: string | null;
}

const initialState: CapabilityModulesState = {
  modules: [],
  loading: true,
  error: null,
};
export const useCapabilityModulesStore = create<CapabilityModulesState>(() => initialState);

const validId = (value: unknown): value is string =>
  typeof value === "string" && /^[a-z0-9][a-z0-9-]*$/.test(value);

const validRoute = (value: unknown): value is string =>
  typeof value === "string" && value.length < 256 &&
  /^\/[a-z0-9-]+(?:\/(?:[a-z0-9-]+|:[a-z][a-z0-9_]*))*$/.test(value);

const validTab = (value: unknown): value is string =>
  typeof value === "string" && /^[a-z][a-z0-9-]*$/.test(value);

function parseEntry(value: unknown): FrontendModuleManifestItem {
  if (!value || typeof value !== "object") throw new Error("能力模块清单条目无效");
  const item = value as Record<string, unknown>;
  if (
    !validId(item.package_id) || !validId(item.module_id) ||
    typeof item.manifest_sha256 !== "string" || !/^[a-f0-9]{64}$/.test(item.manifest_sha256) ||
    !Array.isArray(item.routes) || !item.routes.every(validRoute) ||
    (item.settings_tab !== undefined && !validTab(item.settings_tab)) ||
    (item.routes.length === 0 && !item.settings_tab)
  ) {
    throw new Error("能力模块清单条目无效");
  }
  return {
    package_id: item.package_id,
    module_id: item.module_id,
    manifest_sha256: item.manifest_sha256,
    routes: item.routes,
    settings_tab: item.settings_tab,
  };
}

async function readJson(path: string, signal?: AbortSignal): Promise<unknown> {
  const response = await authenticatedWebFetch(path, { signal, redirect: "error", cache: "no-store" });
  if (!response.ok) {
    const error = await response.json().catch(() => null);
    throw new Error(error?.message ?? `读取能力模块失败: HTTP ${response.status}`);
  }
  return response.json();
}

async function readModuleSource(item: FrontendModuleManifestItem): Promise<string> {
  const args = { moduleId: item.module_id, manifestSha256: item.manifest_sha256 };
  if (!shouldUseHttpBackend()) return runtimeInvoke<string>("load_frontend_module", args);
  const query = new URLSearchParams({ manifest_sha256: item.manifest_sha256 });
  const artifact = await readJson(`/capability-modules/${item.module_id}?${query}`);
  if (isTauriRuntime()) return runtimeInvoke<string>("verify_frontend_module", { ...args, artifact });
  if (!artifact || typeof artifact !== "object" || !("source" in artifact) || typeof artifact.source !== "string") {
    throw new Error("能力模块内容无效");
  }
  return artifact.source;
}

function moduleComponent(item: FrontendModuleManifestItem): ComponentType {
  return lazy(async () => {
    const source = await readModuleSource(item);
    if (!source.startsWith(`// a4n-frontend-runtime:${runtimeVersion}\n`)) {
      throw new Error(`能力模块 ${item.module_id} 与当前应用版本不兼容`);
    }
    const moduleUrl = URL.createObjectURL(new Blob([source], { type: "text/javascript" }));
    try {
      const imported = await import(/* @vite-ignore */ moduleUrl);
      const Page = imported.default;
      if (typeof Page !== "function") throw new Error(`能力模块 ${item.module_id} 缺少页面组件`);
      const stylesheet = imported.__a4nStylesheet;
      if (typeof stylesheet !== "string" || !stylesheet) return { default: Page };
      return { default: function CapabilityPage() {
        useLayoutEffect(() => {
          const style = document.createElement("style");
          style.textContent = stylesheet;
          document.head.appendChild(style);
          return () => style.remove();
        }, []);
        return createElement(Page);
      } };
    } finally {
      URL.revokeObjectURL(moduleUrl);
    }
  });
}

async function refreshCapabilityModules(signal: AbortSignal) {
  useCapabilityModulesStore.setState({ loading: true });
  if (isTauriRuntime() && !isDesktopTauriRuntime()) {
    useCapabilityModulesStore.setState({ modules: [], loading: false, error: null });
    return;
  }
  try {
    const payload = (shouldUseHttpBackend()
      ? await readJson("/meta/frontend-modules", signal)
      : await runtimeInvoke<unknown>("get_frontend_module_manifest")) as { schema_version?: unknown; modules?: unknown } | null;
    if (signal.aborted) return;
    if (payload?.schema_version !== 3 || !Array.isArray(payload.modules)) throw new Error("能力模块清单格式无效");
    const previous = useCapabilityModulesStore.getState().modules;
    const seenIds = new Set<string>();
    const seenRoutes = new Set<string>();
    const seenTabs = new Set<string>();
    const modules = payload.modules.map((raw) => {
      const item = parseEntry(raw);
      const routes = item.routes.map((route) => route.replace(/:[^/]+/g, ":"));
      if (seenIds.has(item.module_id) || new Set(routes).size !== routes.length ||
          routes.some((route) => seenRoutes.has(route))) throw new Error("能力模块路由重复");
      if (item.settings_tab) {
        if (seenTabs.has(item.settings_tab)) throw new Error("能力模块设置面板重复");
        seenTabs.add(item.settings_tab);
      }
      seenIds.add(item.module_id);
      routes.forEach((route) => seenRoutes.add(route));
      const current = previous.find((module) => module.moduleId === item.module_id &&
        module.manifestSha256 === item.manifest_sha256 && module.packageId === item.package_id);
      return {
        packageId: item.package_id,
        moduleId: item.module_id,
        manifestSha256: item.manifest_sha256,
        routes: item.routes,
        settingsTab: item.settings_tab,
        Component: current?.Component ?? moduleComponent(item),
      };
    });
    useCapabilityModulesStore.setState({
      modules,
      loading: false,
      error: null,
    });
  } catch (error) {
    if (!signal.aborted) {
      useCapabilityModulesStore.setState({
        modules: [], loading: false, error: extractErrorMessage(error, "能力模块清单读取失败"),
      });
    }
  }
}

export function notifyCapabilityModulesChanged(): void {
  if (typeof window !== "undefined") {
    window.dispatchEvent(new Event(CAPABILITY_MODULES_CHANGED_EVENT));
  }
}

export function useCapabilityModules(): CapabilityModulesState {
  const state = useCapabilityModulesStore();
  useEffect(() => {
    let inFlight: AbortController | undefined;
    const refresh = () => {
      inFlight?.abort();
      inFlight = new AbortController();
      void refreshCapabilityModules(inFlight.signal);
    };
    refresh();
    window.addEventListener(CAPABILITY_MODULES_CHANGED_EVENT, refresh);
    window.addEventListener("focus", refresh);
    return () => {
      inFlight?.abort();
      window.removeEventListener(CAPABILITY_MODULES_CHANGED_EVENT, refresh);
      window.removeEventListener("focus", refresh);
      useCapabilityModulesStore.setState(initialState);
    };
  }, []);
  return state;
}
