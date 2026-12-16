import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";

const REGISTER_ID = "a4n:register-shared-frontend-runtime";
const REGISTER_VIRTUAL_ID = "\0a4n-register-shared-frontend-runtime";

export function readFrontendRuntime(frontendRoot) {
  return JSON.parse(fs.readFileSync(path.join(frontendRoot, "src/capabilities/sharedRuntimeModules.json"), "utf8"));
}

function sourcePath(frontendRoot, source) {
  return path.resolve(frontendRoot, source);
}

function resolveLocalImport(frontendRoot, source, importer) {
  if (!source.startsWith(".") && !path.isAbsolute(source)) return null;
  const candidate = path.resolve(path.dirname(importer.split("?", 1)[0]), source);
  for (const file of [candidate, ...[".tsx", ".ts", ".jsx", ".js"].map((extension) => `${candidate}${extension}`),
    ...["index.tsx", "index.ts", "index.jsx", "index.js"].map((name) => path.join(candidate, name))]) {
    if (fs.existsSync(file) && fs.statSync(file).isFile()) return path.normalize(file);
  }
  return null;
}

function exportsFromSource(source, typescript) {
  const ast = typescript.createSourceFile("shared-runtime.tsx", source, typescript.ScriptTarget.Latest, true);
  const names = new Set();
  const exported = (node) => node.modifiers?.some((modifier) => modifier.kind === typescript.SyntaxKind.ExportKeyword);
  for (const node of ast.statements) {
    if (typescript.isFunctionDeclaration(node) || typescript.isClassDeclaration(node) ||
        typescript.isEnumDeclaration(node) || typescript.isModuleDeclaration(node)) {
      if (exported(node) && node.name && typescript.isIdentifier(node.name)) names.add(node.name.text);
    } else if (typescript.isVariableStatement(node) && exported(node)) {
      for (const declaration of node.declarationList.declarations) {
        if (typescript.isIdentifier(declaration.name)) names.add(declaration.name.text);
      }
    } else if (typescript.isExportDeclaration(node) && !node.isTypeOnly && node.exportClause &&
               typescript.isNamedExports(node.exportClause)) {
      for (const element of node.exportClause.elements) {
        if (!element.isTypeOnly) names.add(element.name.text);
      }
    } else if (typescript.isExportAssignment(node) && !node.isExportEquals) {
      names.add("default");
    }
  }
  return [...names].filter((name) => /^[A-Za-z_$][\w$]*$/.test(name));
}

export function createFrontendSharedRuntimePlugin(frontendRoot, { externalize = false } = {}) {
  const { modules } = readFrontendRuntime(frontendRoot);
  const require = createRequire(path.join(frontendRoot, "package.json"));
  const typescript = require("typescript");
  const moduleById = new Map(modules.map((entry) => [entry.id, entry]));
  const localByPath = new Map(modules
    .filter((entry) => entry.source.startsWith("src/"))
    .map((entry) => [sourcePath(frontendRoot, entry.source), entry]));
  const packageByName = new Map(modules
    .filter((entry) => !entry.source.startsWith("src/"))
    .map((entry) => [entry.source, entry]));
  const virtualById = new Map(modules.map((entry) => [entry.id, `\0a4n-shared-runtime:${entry.id}`]));
  const entryExports = new Map();

  for (const entry of modules) {
    if (entry.source.startsWith("src/")) {
      entryExports.set(entry.id, exportsFromSource(fs.readFileSync(sourcePath(frontendRoot, entry.source), "utf8"), typescript));
    } else {
      entryExports.set(entry.id, Object.keys(require(entry.source)).filter((name) => name !== "default" && /^[A-Za-z_$][\w$]*$/.test(name)));
    }
  }

  return {
    name: "a4n-shared-frontend-runtime",
    enforce: "pre",
    resolveId(id, importer) {
      if (id === REGISTER_ID) return REGISTER_VIRTUAL_ID;
      if (!externalize) return null;
      const packageModule = packageByName.get(id);
      if (packageModule) return virtualById.get(packageModule.id);
      if (!importer || importer.startsWith("\0")) return null;
      const resolved = resolveLocalImport(frontendRoot, id, importer);
      return localByPath.has(resolved) ? virtualById.get(localByPath.get(resolved).id) : null;
    },
    load(id) {
      if (id === REGISTER_VIRTUAL_ID) {
        const imports = modules.map((entry, index) => `import * as runtime${index} from ${JSON.stringify(entry.source.startsWith("src/")
          ? sourcePath(frontendRoot, entry.source)
          : entry.source)};`).join("\n");
        const values = modules.map((entry, index) => `${JSON.stringify(entry.id)}: runtime${index}`).join(",\n");
        return `${imports}\nglobalThis.__A4N_FRONTEND_RUNTIME__ = {\n${values}\n};\n`;
      }
      const entry = [...virtualById].find(([, virtualId]) => virtualId === id)?.[0];
      if (!entry || !externalize) return null;
      const names = entryExports.get(entry);
      const hasDefault = names.includes("default") || !moduleById.get(entry).source.startsWith("src/");
      return [
        `const runtime = globalThis.__A4N_FRONTEND_RUNTIME__?.[${JSON.stringify(entry)}];`,
        "if (!runtime) throw new Error(\"Core 前端共享运行时尚未就绪\");",
        ...(hasDefault ? ["const defaultExport = runtime.default ?? runtime;", "export { defaultExport as default };"] : []),
        ...names.filter((name) => name !== "default").map((name) => `export const ${name} = runtime.${name};`),
      ].join("\n");
    },
  };
}
