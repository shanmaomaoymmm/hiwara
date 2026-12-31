/*
 * 麒麟 Kirin (aarch64) 兼容 shim（参考 bilibili-download）。
 *
 * 银河麒麟 V10 SP1 的 glibc 2.31 打了私有补丁，额外导出三个 IFUNC 符号：
 *   mesa_memcpy / mesa_memmove / mesa_memset @ GLIBC_2.17
 * 该机器的系统 Mesa（libEGL_mesa.so.0 等）引用了这三个符号。便携包用包内
 * Debian glibc 启动时没有这些私有符号，系统 Mesa 一被加载就报错：
 *   symbol lookup error: .../libEGL_mesa.so.0: undefined symbol: mesa_memcpy
 *
 * 本 shim 用标准 libc 实现这三个符号并以 GLIBC_2.17 版本导出，LD_PRELOAD
 * 后系统 Mesa 即可解析。仅 arm64-hw 麒麟专用包内置，不影响通用包。
 */
#include <string.h>

void *mesa_memcpy(void *dst, const void *src, size_t n) {
    return memcpy(dst, src, n);
}

void *mesa_memmove(void *dst, const void *src, size_t n) {
    return memmove(dst, src, n);
}

void *mesa_memset(void *dst, int c, size_t n) {
    return memset(dst, c, n);
}
