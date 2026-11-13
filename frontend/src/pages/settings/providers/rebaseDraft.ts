export function rebaseDraft<T>(baseline: T, draft: T, latest: T): { draft: T; conflicting: boolean } {
  let conflicting = false;
  const equal = (left: unknown, right: unknown) => JSON.stringify(left) === JSON.stringify(right);
  const object = (value: unknown): value is Record<string, unknown> => value !== null && typeof value === "object" && !Array.isArray(value);
  const merge = (base: unknown, local: unknown, remote: unknown): unknown => {
    if (equal(local, base)) return remote;
    if (equal(remote, base) || equal(local, remote)) return local;
    if (object(base) && object(local) && object(remote)) {
      return Object.fromEntries([...new Set([...Object.keys(base), ...Object.keys(local), ...Object.keys(remote)])]
        .map((key) => [key, merge(base[key], local[key], remote[key])]));
    }
    conflicting = true;
    return local;
  };
  return { draft: merge(baseline, draft, latest) as T, conflicting };
}
