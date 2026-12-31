/*
 * hiwara_compat.dll —— 老版 Windows (Vista / Win7) 运行期兼容层。
 *
 * Rust std 在 Windows 目标上静态导入若干 Win8+ API，Win7 加载器在解析 IAT 阶段
 * 就会以 0xC0000139 失败。配合 patch_pe_win7.py 的导入表改写，将其重定向到本 DLL。
 *
 * 导出：
 *   ProcessPrng                  -> advapi32!SystemFunction036 (RtlGenRandom)
 *   WaitOnAddress                -> CONDITION_VARIABLE 模拟（Win7 无此 API）
 *   WakeByAddressAll / Single    -> 同上
 *   RoOriginateErrorW            -> no-op stub（WinRT 错误 API）
 *
 * 不依赖 CRT（仅 Win32 API），可在纯净 Vista / Win7 上运行。
 */
#define WIN32_LEAN_AND_MEAN
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0600
#endif
#include <windows.h>
#include <winsock2.h>
#include <string.h>

typedef BOOLEAN(WINAPI *PFN_RTLGENRANDOM)(PVOID Buffer, ULONG BufferLength);

/* Win8+ 自带这些 API 的原生实现，优先调用；仅 Win7/Vista 回退到下面的模拟实现，
 * 避免自实现同步/随机函数干扰 Win10+ 上的 Tokio 与 rustls。 */
static FARPROC compat_native_proc(const char *dll, const char *name) {
    HMODULE mod = GetModuleHandleA(dll);
    if (mod == NULL) mod = LoadLibraryA(dll);
    if (mod == NULL) return NULL;
    return GetProcAddress(mod, name);
}

#define TRY_NATIVE_CALL(dll, name, type, ...) do {                       \
    static type pfn = NULL;                                              \
    if (pfn == NULL) {                                                   \
        FARPROC raw = compat_native_proc(dll, name);                     \
        if (raw != NULL) pfn = (type)(void *)raw;                        \
    }                                                                    \
    if (pfn != NULL) return pfn(__VA_ARGS__);                            \
} while (0)

typedef BOOL(WINAPI *PFN_PROCESSPRNG)(PBYTE, SIZE_T);
__declspec(dllexport) BOOL WINAPI ProcessPrng(PBYTE pbData, SIZE_T cbData) {
    static PFN_RTLGENRANDOM pfn = NULL;
    TRY_NATIVE_CALL("bcryptprimitives.dll", "ProcessPrng", PFN_PROCESSPRNG, pbData, cbData);
    if (pfn == NULL) {
        HMODULE advapi32 = LoadLibraryW(L"advapi32.dll");
        if (advapi32 != NULL) {
            pfn = (PFN_RTLGENRANDOM)(void *)GetProcAddress(advapi32, "SystemFunction036");
        }
    }
    if (pfn == NULL) return FALSE;
    while (cbData > 0) {
        ULONG chunk = ((SIZE_T)(ULONG)-1 < cbData) ? (ULONG)-1 : (ULONG)cbData;
        if (!pfn(pbData, chunk)) return FALSE;
        pbData += chunk;
        cbData -= chunk;
    }
    return TRUE;
}

typedef struct tagWAIT_ENTRY {
    PVOID Address;
    CONDITION_VARIABLE Cv;
    struct tagWAIT_ENTRY *Next;
} WAIT_ENTRY;

static CRITICAL_SECTION g_cs;
static int g_cs_ready = 0;
static WAIT_ENTRY *g_entries = NULL;

static void init_cs(void) {
    if (!g_cs_ready) {
        InitializeCriticalSection(&g_cs);
        g_cs_ready = 1;
    }
}

static WAIT_ENTRY *find_entry(PVOID Address) {
    WAIT_ENTRY *p;
    for (p = g_entries; p != NULL; p = p->Next) {
        if (p->Address == Address) return p;
    }
    return NULL;
}

static WAIT_ENTRY *find_or_create(PVOID Address) {
    WAIT_ENTRY *p = find_entry(Address);
    if (p != NULL) return p;
    p = (WAIT_ENTRY *)HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, sizeof(*p));
    if (p == NULL) return NULL;
    p->Address = Address;
    InitializeConditionVariable(&p->Cv);
    p->Next = g_entries;
    g_entries = p;
    return p;
}

typedef BOOL(WINAPI *PFN_WAITONADDRESS)(volatile VOID *, PVOID, SIZE_T, DWORD);
typedef VOID(WINAPI *PFN_WAKEBYADDRESS)(PVOID);
__declspec(dllexport) BOOL WINAPI WaitOnAddress(
    volatile VOID *Address, PVOID CompareAddress, SIZE_T AddressSize, DWORD dwMilliseconds) {
    DWORD start;
    WAIT_ENTRY *entry;
    TRY_NATIVE_CALL("kernel32.dll", "WaitOnAddress", PFN_WAITONADDRESS,
                    Address, CompareAddress, AddressSize, dwMilliseconds);
    start = GetTickCount();
    init_cs();
    EnterCriticalSection(&g_cs);
    entry = find_or_create((PVOID)Address);
    if (entry == NULL) {
        LeaveCriticalSection(&g_cs);
        return FALSE;
    }
    for (;;) {
        DWORD remain;
        if (memcmp((const void *)Address, CompareAddress, AddressSize) != 0) break;
        if (dwMilliseconds == INFINITE) {
            remain = INFINITE;
        } else {
            DWORD elapsed = GetTickCount() - start;
            remain = (elapsed >= dwMilliseconds) ? 0 : (dwMilliseconds - elapsed);
        }
        if (!SleepConditionVariableCS(&entry->Cv, &g_cs, remain)) {
            LeaveCriticalSection(&g_cs);
            return FALSE;
        }
    }
    LeaveCriticalSection(&g_cs);
    return TRUE;
}

__declspec(dllexport) VOID WINAPI WakeByAddressAll(PVOID Address) {
    WAIT_ENTRY *entry;
    TRY_NATIVE_CALL("kernel32.dll", "WakeByAddressAll", PFN_WAKEBYADDRESS, Address);
    init_cs();
    EnterCriticalSection(&g_cs);
    entry = find_entry(Address);
    if (entry != NULL) WakeAllConditionVariable(&entry->Cv);
    LeaveCriticalSection(&g_cs);
}

__declspec(dllexport) VOID WINAPI WakeByAddressSingle(PVOID Address) {
    WAIT_ENTRY *entry;
    TRY_NATIVE_CALL("kernel32.dll", "WakeByAddressSingle", PFN_WAKEBYADDRESS, Address);
    init_cs();
    EnterCriticalSection(&g_cs);
    entry = find_entry(Address);
    if (entry != NULL) WakeConditionVariable(&entry->Cv);
    LeaveCriticalSection(&g_cs);
}

__declspec(dllexport) BOOL WINAPI RoOriginateErrorW(HRESULT error, UINT cchError, PCWSTR wzError) {
    (void)error; (void)cchError; (void)wzError;
    return FALSE;
}

/* ---------- GetHostNameW (Win10+ ws2_32 API) ----------
 * Rust std 在部分版本直接静态导入 ws2_32!GetHostNameW；Win7 只有 GetHostNameA。
 * 用 gethostname + MultiByteToWideChar 实现等价语义。
 */
__declspec(dllexport) int WINAPI GetHostNameW(PWSTR Name, int NameLen) {
    CHAR buf[256];
    int r = gethostname(buf, (int)sizeof(buf) - 1);
    int n;
    if (r != 0) return SOCKET_ERROR;
    buf[sizeof(buf) - 1] = '\0';
    n = MultiByteToWideChar(CP_UTF8, 0, buf, -1, Name, NameLen);
    if (n <= 0) return SOCKET_ERROR;
    return 0;
}
