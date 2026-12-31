import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import path from "path";
import fs from "fs";
import { fileURLToPath } from "url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));

// Windows Git Bash 下 process.cwd() 可能给出小写盘符（c:\...），
// 与 Vite HTML 代理模块使用的大写盘符（C:/...）不一致，导致 vite build 报
// "No matching HTML proxy module found"。显式统一盘符大小写。
const root = process.platform === 'win32'
  ? path.resolve(__dirname).replace(/^([a-z]):/, (_, drive: string) => `${drive.toUpperCase()}:`)
  : path.resolve(__dirname);

const host = process.env.TAURI_DEV_HOST;

// 从 package.json 读取版本号
const pkg = JSON.parse(fs.readFileSync(path.resolve(__dirname, 'package.json'), 'utf-8'));
const appVersion = pkg.version;

// 获取构建时间
const buildTime = new Date().toLocaleString('zh-CN', {
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
  hour: '2-digit',
  minute: '2-digit'
}).replace(/\//g, '-');

// https://vite.dev/config/
export default defineConfig(async () => ({
  root,
  plugins: [vue()],
  resolve: {
    alias: {
      "@": path.resolve(__dirname, "src"),
    },
  },
  css: {
    preprocessorOptions: {
      scss: {
        additionalData: `@use "@/assets/mixins" as *;\n`,
      },
    },
  },
  build: {
    // 将构建目标设置为最新标准，允许使用顶层 await 等现代语法
    target: 'esnext',
  },
  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
        protocol: "ws",
        host,
        port: 1421,
      }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: [
        "**/src-tauri/**",
        "**/tauri-plugin-*/**"
      ],
    },
  },
  define: {
    __BUILD_TIME__: JSON.stringify(buildTime),
    __APP_VERSION__: JSON.stringify(appVersion)
  }
}));
