import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import path from 'path';

export default defineConfig({
  plugins: [react()],
  resolve: {
    alias: {
      '@': path.resolve(__dirname, './src'),
    },
  },
  server: {
    port: 5173,
    strictPort: true,
    proxy: {
      '/api': {
        target: 'http://127.0.0.1:45678',
        changeOrigin: true,
      },
      '/ws': {
        target: 'ws://127.0.0.1:45678',
        ws: true,
      },
    },
    watch: {
      ignored: ['**/release/**', '**/dist-server/**', '**/src-tauri/**', '**/.git/**'],
    },
  },
  clearScreen: false,
});
