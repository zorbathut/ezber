import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import Ajv2020 from "ajv/dist/2020.js";
import standaloneCode from "ajv/dist/standalone/index.js";
import type { Plugin } from "vite";
import { defineConfig } from "vitest/config";

const SCHEMAS_PATH = fileURLToPath(new URL("./src/generated/schemas.json", import.meta.url));
const VALIDATORS_ID = "virtual:ipc-validators";
const VALIDATORS_RESOLVED = `\0${VALIDATORS_ID}`;

type SchemasFile = { error: object; responses: Record<string, object> };

/**
 * Compiles the generated JSON Schemas into validator code at build time, as `virtual:ipc-validators`. Compiling them in the page instead would need `unsafe-eval`, which the page's CSP does not allow.
 */
function ipcValidators(): Plugin {
  return {
    name: "shuhari-ipc-validators",
    resolveId(id) {
      return id === VALIDATORS_ID ? VALIDATORS_RESOLVED : undefined;
    },
    load(id) {
      if (id !== VALIDATORS_RESOLVED) {
        return undefined;
      }
      this.addWatchFile(SCHEMAS_PATH);
      const schemas: SchemasFile = JSON.parse(readFileSync(SCHEMAS_PATH, "utf8"));
      // schemars annotates numbers with formats it knows (`int64`, `float`, …); their ranges are the integers' and floats' own, so they are accepted as such rather than checked.
      const ajv = new Ajv2020({
        strict: true,
        allErrors: true,
        code: { source: true, esm: true },
        formats: { int64: true, uint64: true, int32: true, uint32: true, uint16: true, uint8: true, float: true, double: true },
      });
      const exports: Record<string, string> = { error: "error" };
      ajv.addSchema(schemas.error, "error");
      for (const [command, schema] of Object.entries(schemas.responses)) {
        ajv.addSchema(schema, `response_${command}`);
        exports[`response_${command}`] = `response_${command}`;
      }
      const code = standaloneCode(ajv, exports);
      if (/\brequire\(/.test(code)) {
        this.error("the compiled validators need ajv's runtime helpers through require(), which an ES module page cannot load");
      }
      const responses = Object.keys(schemas.responses)
        .map((command) => `${JSON.stringify(command)}: response_${command}`)
        .join(", ");
      return `${code}\nexport const validators = { error, responses: { ${responses} } };\n`;
    },
  };
}

export default defineConfig(({ command }) => ({
  plugins: [svelte(), ipcValidators()],
  // The self-drive is compiled into the dev server's page and into development app builds (`tauri build --debug` runs the build with TAURI_ENV_DEBUG=true), never into a release build's assets.
  // The Android front end is built by `tauri android build`, which runs the build with TAURI_ENV_PLATFORM=android.
  define: {
    __SHUHARI_SELFDRIVE__: JSON.stringify(command === "serve" || process.env.TAURI_ENV_DEBUG === "true"),
    __SHUHARI_ANDROID__: JSON.stringify(process.env.TAURI_ENV_PLATFORM === "android"),
  },
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { target: "es2022" },
  test: { environment: "node", include: ["src/**/*.test.ts"] },
}));
