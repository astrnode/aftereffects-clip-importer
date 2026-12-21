import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    include: ["tests/web/**/*.test.js"],
    environment: "jsdom",
    coverage: {
      provider: "v8",
      include: ["clipbridge/web/viewer.js", "clipbridge/web/components.jsx", "clipbridge/web/workspace-components.jsx"],
      reporter: ["text", "lcov"],
      reportsDirectory: "coverage/web",
    },
  },
});
