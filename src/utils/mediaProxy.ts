import { invoke } from '@tauri-apps/api/core'

let gatewayBase = ''

/** 启动时读取一次 Rust 本地网关地址，供后续同步包装媒体 / 图片地址。 */
export async function initMediaProxy(): Promise<void> {
  try {
    gatewayBase = (await invoke<string>('get_gateway_url')).trim()
  } catch (error) {
    console.error('读取本地转发网关地址失败:', error)
    gatewayBase = ''
  }
}

/**
 * 将远程 http(s) 媒体 / 图片包装成经 Rust 网关转发的本地地址。
 * 本地资源、相对路径、data/blob URL 原样返回；网关不可用时退回原始地址。
 */
export function relayUrl(url: string): string {
  if (!gatewayBase || !/^https?:\/\//i.test(url)) return url
  return `${gatewayBase}/relay?url=${encodeURIComponent(url)}`
}
