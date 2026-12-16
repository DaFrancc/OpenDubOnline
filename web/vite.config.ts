import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig } from 'vite'

// During development, `npm run dev` serves the site with live reload and
// forwards the WebSocket to a host program running on its default port.
export default defineConfig({
  plugins: [svelte()],
  server: {
    proxy: {
      '/ws': { target: 'wss://localhost:7878', ws: true, secure: false },
    },
  },
})
