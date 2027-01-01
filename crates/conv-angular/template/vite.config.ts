import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [react()],
  // The controller classes rely on class fields being assigned, as in Angular.
  build: { target: 'es2022' },
});
