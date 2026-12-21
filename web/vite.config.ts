import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: {
    // Lokal gestartetes Basecamp (`cargo run -p fybasecamp -- serve`); ohne Backend: Demo-Daten.
    proxy: { "/api": "http://127.0.0.1:8080" },
  },
});
