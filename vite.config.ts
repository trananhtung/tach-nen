import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 5189, strictPort: true, watch: { ignored: ["**/src-tauri/**", "**/target/**", "**/crates/**"] } },
  // The oldest WebKit the app can meet is the one of macOS 13.4.
  build: { target: ["chrome120", "safari16.4"] },
});
