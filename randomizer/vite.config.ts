import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';
import { viteSingleFile } from 'vite-plugin-singlefile';
import pkg from './package.json' with { type: 'json' };

// The output is ONE self-contained HTML file (dist/index.html) that works when
// opened over file://. Everything (JS, CSS, the seed catalogue) is inlined.
// build.sh copies it into the mod folder as randomizer.html.
export default defineConfig({
  base: './',
  define: {
    __APP_VERSION__: JSON.stringify(pkg.version),
  },
  plugins: [react(), viteSingleFile({ removeViteModuleLoader: true })],
  server: {
    // The catalogue lives in the Rust crate (../data/catalogue.json).
    fs: { allow: ['..'] },
  },
  build: {
    target: 'chrome120',
    assetsInlineLimit: Number.MAX_SAFE_INTEGER,
    cssCodeSplit: false,
    reportCompressedSize: false,
  },
});
