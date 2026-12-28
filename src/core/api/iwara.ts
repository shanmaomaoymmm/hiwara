import { invoke } from '@tauri-apps/api/core';
import {
  ImageRateLimitError,
  imageScheduler,
  parseRetryAfterMs,
} from './imageScheduler';

const referersArr = [
  'https://www.iwara.tv/',
  'https://www.iwara.ai/',
];
const xSiteArr = ['www.iwara.tv', 'www.iwara.ai'];

/**
 * 根据 isAI 参数动态获取 referer 和 xSite
 * isAI = false → iwara.tv (索引0)
 * isAI = true  → iwara.ai (索引1)
 */
function getRefererAndSite(isAI: boolean): { referer: string; xSite: string } {
  const index = isAI ? 1 : 0;
  return {
    referer: referersArr[index],
    xSite: xSiteArr[index],
  };
}

// 发送GET请求(iwara)
export async function getSendRequestIwara(url: string, isAI: boolean, headers?: any, query?: any) {
  try {
    // 构建查询字符串
    let finalUrl = url;
    if (query) {
      const queryParams = new URLSearchParams();
      Object.keys(query).forEach(key => {
        if (query[key] !== undefined && query[key] !== null) {
          queryParams.append(key, String(query[key]));
        }
      });
      const queryString = queryParams.toString();
      if (queryString) {
        finalUrl += `?${queryString}`;
      }
    }

    console.log(finalUrl);
    // 合并默认头信息和用户传入的头信息
    const { referer, xSite } = getRefererAndSite(isAI);
    const requestHeaders: Record<string, string> = {
      'Content-Type': 'application/json',
      'User-Agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36',
      'Referer': referer,
      'X-Site': xSite,
      'Accept-Encoding': 'gzip, deflate, br', // 支持压缩编码
      ...(headers || {}),
    };

    // 使用我们创建的自定义网络请求命令，模拟浏览器请求
    const response: any = await invoke('get_https_request', {
      url: finalUrl,
      headers: requestHeaders
    });

    // 检查响应状态
    if (response.status < 200 || response.status >= 300) {
      throw new Error(`Request failed with status ${response.status}`);
    }

    // 尝试解析 JSON，如果失败则返回文本
    let data: any = null;
    const contentType = response.headers['Content-Type'] || response.headers['content-type'];

    // 检查内容是否为JSON
    if (contentType && contentType.includes('application/json')) {
      try {
        // 如果是JSON，解析它
        data = JSON.parse(response.data);
      } catch (e) {
        console.warn('Failed to parse JSON response:', e);
        console.warn('Raw response data:', response.data);
        data = response.data;
      }
    } else {
      // 不是JSON则直接使用响应数据
      data = response.data;
    }

    return {
      ok: response.status >= 200 && response.status < 300,
      status: response.status,
      data: data,
    };
  } catch (error) {
    console.error('GET request failed:', error);
    throw error;
  }
}

// 发送POST请求(iwara) 
export async function postSendRequestIwara(url: string, isAI: boolean, headers?: any, body?: any) {
  try {
    // 合并默认头信息和用户传入的头信息
    const { referer, xSite } = getRefererAndSite(isAI);
    const requestHeaders: Record<string, string> = {
      'Content-Type': 'application/json',
      'User-Agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36',
      'Referer': referer,
      'X-Site': xSite,
      'Accept-Encoding': 'gzip, deflate, br', // 支持压缩编码
      ...(headers || {}),
    };

    // 使用我们创建的自定义网络请求命令，模拟浏览器请求
    const response: any = await invoke('post_https_request', {
      url,
      headers: requestHeaders,
      body: body ? JSON.stringify(body) : undefined
    });

    // 检查响应状态
    if (response.status < 200 || response.status >= 300) {
      throw new Error(`Request failed with status ${response.status}`);
    }

    // 尝试解析 JSON，如果失败则返回文本
    let data: any = null;
    const contentType = response.headers['Content-Type'] || response.headers['content-type'];

    // 检查内容是否为JSON
    if (contentType && contentType.includes('application/json')) {
      try {
        // 如果是JSON，解析它
        data = JSON.parse(response.data);
      } catch (e) {
        console.warn('Failed to parse JSON response:', e);
        console.warn('Raw response data:', response.data);
        data = response.data;
      }
    } else {
      // 不是JSON则直接使用响应数据
      data = response.data;
    }

    return {
      ok: response.status >= 200 && response.status < 300,
      status: response.status,
      data: data,
    };
  } catch (error) {
    console.error('POST request failed:', error);
    throw error;
  }
}

// 发送DELETE请求(iwara) 
export async function deleteSendRequestIwara(url: string, isAI: boolean, headers?: any) {
  try {
    // 合并默认头信息和用户传入的头信息
    const { referer, xSite } = getRefererAndSite(isAI);
    const requestHeaders: Record<string, string> = {
      'Content-Type': 'application/json',
      'User-Agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36',
      'Referer': referer,
      'X-Site': xSite,
      'Accept-Encoding': 'gzip, deflate, br', // 支持压缩编码
      ...(headers || {}),
    };

    // 使用我们创建的自定义网络请求命令，模拟浏览器请求
    const response: any = await invoke('delete_https_request', {
      url,
      headers: requestHeaders
    });

    // 检查响应状态
    if (response.status < 200 || response.status >= 300) {
      throw new Error(`Request failed with status ${response.status}`);
    }

    // 尝试解析 JSON，如果失败则返回文本
    let data: any = null;
    const contentType = response.headers['Content-Type'] || response.headers['content-type'];

    // 检查内容是否为JSON
    if (contentType && contentType.includes('application/json')) {
      try {
        // 如果是JSON，解析它
        data = JSON.parse(response.data);
      } catch (e) {
        console.warn('Failed to parse JSON response:', e);
        console.warn('Raw response data:', response.data);
        data = response.data;
      }
    } else {
      // 不是JSON则直接使用响应数据
      data = response.data;
    }

    return {
      ok: response.status >= 200 && response.status < 300,
      status: response.status,
      data: data,
    };
  } catch (error) {
    console.error('DELETE request failed:', error);
    throw error;
  }
}

async function fetchImageOnce(url: string, isAI: boolean, timeout: number): Promise<string> {
  let timer: ReturnType<typeof setTimeout> | null = null;
  const timeoutPromise = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error(`图片请求超时(${timeout}ms): ${url}`)), timeout);
  });

  const fetchImagePromise = (async (): Promise<string> => {
    const { referer, xSite } = getRefererAndSite(isAI);
    const headers: Record<string, string> = {
      'Accept': 'image/webp,image/apng,image/*,*/*;q=0.8',
      'Referer': referer,
      'X-Site': xSite,
      'User-Agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36'
    };
    const response: any = await invoke('send_https_request_binary', {
      params: {
        url,
        method: 'GET',
        headers
      }
    });
    if (response.status === 429)
      throw new ImageRateLimitError(parseRetryAfterMs(response.headers), response.headers);
    if (response.status < 200 || response.status >= 300)
      throw new Error(`Request failed with status ${response.status}`);
    const uint8Array = new Uint8Array(response.data);
    const blob = new Blob([uint8Array], { type: response.headers['Content-Type'] || 'image/jpeg' });
    return URL.createObjectURL(blob);
  })();

  try {
    return await Promise.race([fetchImagePromise, timeoutPromise]);
  } finally {
    if (timer !== null) clearTimeout(timer);
  }
}

// 带自适应并发池、全局 429 冷却、超时与自动退避重试的图片请求(iwara)
export function getImageIwara(
  url: string,
  isAI: boolean,
  timeout: number = 15000,
  maxRetries: number = 2
): Promise<string> {
  return imageScheduler.run(url, () => fetchImageOnce(url, isAI, timeout), maxRetries);
}
