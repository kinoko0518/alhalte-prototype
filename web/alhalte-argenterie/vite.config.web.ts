import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

export default defineConfig({
  plugins: [svelte()],
  appType: 'spa',
  resolve: {
    conditions: ['svelte', 'browser'],
  },
  build: {
    outDir: 'dist-app',
    emptyOutDir: true,
  },
});
