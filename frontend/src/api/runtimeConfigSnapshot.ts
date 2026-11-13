import { getLocalWebFetchConfig, getLocalWebSearchConfig } from "./localRuntimeSettings";
import { RUNTIME_CONFIG_POLICIES } from "./generated/host";
import type { RuntimeConfigSnapshot as ApiRuntimeConfigSnapshot } from "./generated/host";
import { usesLocalRuntimeSettings, workspaceContext } from "../utils/runtimeMode";

export type RuntimeConfigSnapshot = ApiRuntimeConfigSnapshot;

export function buildRuntimeConfigSnapshot(includeSecrets = true): RuntimeConfigSnapshot | null {
  if (!usesLocalRuntimeSettings()) return null;
  const context = workspaceContext();
  const search = getLocalWebSearchConfig();
  const webSearch = search ? {
    protocol: search.protocol, provider: search.provider, base_url: search.base_url,
    api_key_encrypted: includeSecrets ? search.api_key_encrypted : null,
    model: search.model, max_results: search.max_results, max_uses: search.max_uses,
    max_tokens: search.max_tokens, timeout_secs: search.timeout_secs,
  } : null;
  return {
    schema_version: 3,
    web_search: webSearch,
    web_fetch: getLocalWebFetchConfig(),
    client_context: {
      frontend_kind: context.frontendKind,
      backend_kind: context.backendKind,
      execution_location: context.executionLocation,
    },
  };
}

export function withRuntimeConfigSnapshot(cmd: string, args?: Record<string, unknown>): Record<string, unknown> | undefined {
  if (args && Object.prototype.hasOwnProperty.call(args, "runtime_config_snapshot")) {
    if (args.runtime_config_snapshot == null) {
      const { runtime_config_snapshot: _skip, ...rest } = args;
      return rest;
    }
    return args;
  }
  const policy = RUNTIME_CONFIG_POLICIES[cmd];
  if (!policy) return args;
  const snapshot = buildRuntimeConfigSnapshot(policy === "full");
  return snapshot ? { ...args, runtime_config_snapshot: snapshot } : args;
}
