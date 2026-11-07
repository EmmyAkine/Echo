import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  build: {
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (!id.includes("node_modules")) return;
          if (id.includes("@fluentui")) return "fluent-ui";
          if (id.includes("react-dom") || id.includes("/react/")) return "react";
          if (id.includes("@tauri-apps")) return "tauri";
          if (id.includes("qrcode")) return "qrcode";
        },
      },
    },
  },
  server: {
    port: 5173,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
});
