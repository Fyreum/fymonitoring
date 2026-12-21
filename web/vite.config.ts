import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: {
    // Sobald das Basecamp eine API hat, läuft sie lokal hier.
    proxy: { "/api": "http://127.0.0.1:8080" },
  },
});
