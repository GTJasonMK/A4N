import { mergeConfig } from "vite";
import base from "../../vite.config.ts";

export default mergeConfig(base, { cacheDir: "node_modules/.vite-prompt-sections" });
