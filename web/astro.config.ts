import { defineConfig } from "astro/config";

export default defineConfig({
  output: "static",
  base: "/app/",
  trailingSlash: "always",
  build: {
    format: "directory",
    inlineStylesheets: "never",
  },
  vite: {
    build: {
      assetsInlineLimit: 0,
    },
    worker: { format: "es" },
  },
  devToolbar: { enabled: false },
});
