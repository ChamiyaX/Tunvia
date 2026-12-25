// SPDX-License-Identifier: GPL-3.0-or-later
import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  // Replaced at build time, so a release build cannot contain the fake backend.
  define: { __FAKE__: JSON.stringify(process.env.TUNVIA_FAKE === "1") },
  server: { port: 1420, strictPort: true, host: '127.0.0.1', watch: { ignored: ['**/target/**', '**/src-tauri/**'] } },
  build: { target: 'edge120' },
  test: { environment: 'jsdom', include: ['src/**/*.test.{ts,tsx}'] },
});
