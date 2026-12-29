import { defineConfig } from 'vitest/config'
import vue from '@vitejs/plugin-vue'

export default defineConfig({
  plugins: [vue()],
  clearScreen: false,
  server: { host: '127.0.0.1', port: 1430, strictPort: true },
  build: {
    rolldownOptions: {
      output: {
        codeSplitting: {
          groups: [
            {
              name: 'vendor-vue-tauri',
              test: /[\\/]node_modules[\\/](vue|@vue|@tauri-apps)[\\/]/,
              priority: 30,
            },
            {
              name: 'vendor-icons',
              test: /[\\/]node_modules[\\/]@lucide[\\/]/,
              priority: 25,
            },
            {
              name: 'vendor-naive-core',
              test: /[\\/]node_modules[\\/](vueuc|vooks|seemly|css-render|@css-render|date-fns|evtd|treemate|async-validator|lodash-es)[\\/]/,
              priority: 20,
            },
            {
              // Splitting Naive UI by size creates circular imports during theme initialization.
              name: 'vendor-naive-ui',
              test: /[\\/]node_modules[\\/]naive-ui[\\/]/,
              priority: 15,
            },
            {
              name: 'data-catalog',
              test: /[\\/]data[\\/](tasks|contract)\.json$/,
              priority: 10,
            },
            {
              name: 'app-panels',
              test: /[\\/]src[\\/]components[\\/](CareSettings|SchedulePanel|ActivityOverview|TaskParameters|AccountsManager|WorkspaceSettings)\.vue/,
              priority: 8,
            },
          ],
        },
      },
    },
  },
  test: { environment: 'jsdom', include: ['src/**/*.test.ts'] },
})
