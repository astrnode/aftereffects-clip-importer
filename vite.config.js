import { defineConfig } from "vite";

export default defineConfig({
  root: "clipbridge/web",
  build: {
    outDir: "../web-dist",
    emptyOutDir: true,
    assetsInlineLimit: 0,
    rollupOptions: {
      output: {
        entryFileNames: "viewer.js",
        assetFileNames: "[name][extname]",
      },
    },
  },
});
