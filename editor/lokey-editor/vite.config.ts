import path from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import solidPlugin from "vite-plugin-solid";
import devtools from "solid-devtools/vite";
import tailwindcss from "@tailwindcss/vite";

const rootDir = path.dirname(fileURLToPath(import.meta.url));
const coreSrc = path.resolve(rootDir, "../lokey-editor-core/src");

export default defineConfig({
  plugins: [devtools(), solidPlugin(), tailwindcss()],
  resolve: {
    alias: [
      // `lokey-editor-core` is consumed from source so edits hot-reload without a build step.
      // Subpath aliases must come before the bare package alias, because Vite's alias
      // matching is prefix-based.
      {
        find: "lokey-editor-core/styles.css",
        replacement: path.join(coreSrc, "styles/global.css"),
      },
      {
        find: "lokey-editor-core/components/keymap",
        replacement: path.join(coreSrc, "components/keymap/index.ts"),
      },
      {
        find: "lokey-editor-core/components/led-array",
        replacement: path.join(coreSrc, "components/led-array/index.ts"),
      },
      {
        find: "lokey-editor-core/components/start",
        replacement: path.join(coreSrc, "components/start/index.ts"),
      },
      {
        find: "lokey-editor-core/components",
        replacement: path.join(coreSrc, "components/index.ts"),
      },
      {
        find: "lokey-editor-core/key-action",
        replacement: path.join(coreSrc, "key-action/index.ts"),
      },
      {
        find: "lokey-editor-core/contexts",
        replacement: path.join(coreSrc, "contexts/index.ts"),
      },
      {
        find: "lokey-editor-core/protocol",
        replacement: path.join(coreSrc, "protocol/index.ts"),
      },
      {
        find: "lokey-editor-core",
        replacement: path.join(coreSrc, "index.ts"),
      },
      {
        find: "solid-js",
        replacement: path.resolve(rootDir, "node_modules/solid-js"),
      },
    ],
  },
  server: {
    port: 3000,
  },
  build: {
    target: "esnext",
  },
});
