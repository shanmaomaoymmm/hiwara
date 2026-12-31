import { invoke } from '@tauri-apps/api/core'

interface RustHttpResponse {
  status: number
  headers: Record<string, string>
  data: string
}

function toResult(response: RustHttpResponse) {
  const ok = response.status >= 200 && response.status < 300
  if (!ok) throw new Error(`HTTP error! status: ${response.status}`)
  const contentType = Object.entries(response.headers).find(
    ([key]) => key.toLowerCase() === 'content-type'
  )?.[1] || ''
  let data: any = null
  if (contentType.includes('application/json')) {
    try {
      data = JSON.parse(response.data)
    } catch {
      data = response.data
    }
  } else {
    data = response.data
  }
  return { ok, status: response.status, statusText: '', data }
}

// 发送GET请求（通用，统一经 Rust 层并受代理设置控制）
export async function getSendRequest(url: string, headers?: any, query?: any) {
  try {
    let finalUrl = url
    if (query) {
      const queryParams = new URLSearchParams()
      Object.keys(query).forEach(key => {
        if (query[key] !== undefined && query[key] !== null) {
          queryParams.append(key, String(query[key]))
        }
      })
      const queryString = queryParams.toString()
      if (queryString) finalUrl += `?${queryString}`
    }
    const requestHeaders: Record<string, string> = {
      'Content-Type': 'application/json',
      ...(headers || {}),
    }
    const response = await invoke<RustHttpResponse>('get_https_request', {
      url: finalUrl,
      headers: requestHeaders,
    })
    return toResult(response)
  } catch (error) {
    console.error('GET request failed:', error)
    throw error
  }
}

// 发送POST请求（通用）
export async function postSendRequest(url: string, headers?: any, body?: any) {
  try {
    const requestHeaders: Record<string, string> = {
      'Content-Type': 'application/json',
      ...(headers || {}),
    }
    const response = await invoke<RustHttpResponse>('post_https_request', {
      url,
      headers: requestHeaders,
      body: body ? JSON.stringify(body) : undefined,
    })
    return toResult(response)
  } catch (error) {
    console.error('POST request failed:', error)
    throw error
  }
}

// 发送DELETE请求（通用）
export async function deleteRequest(url: string, headers?: any): Promise<any> {
  try {
    const requestHeaders: Record<string, string> = {
      'Content-Type': 'application/json',
      ...(headers || {}),
    }
    const response = await invoke<RustHttpResponse>('delete_https_request', {
      url,
      headers: requestHeaders,
    })
    return toResult(response)
  } catch (error) {
    console.error('DELETE request failed:', error)
    throw error
  }
}
