/*
 * hiwara-desktop.exe -- Windows compat launcher (XP / Vista / Win7).
 *
 * Same architecture as bilibili-download's compat launcher:
 *   1. Start hiwara-compat.exe --serve-local --port 0 --port-file <temp> hidden.
 *   2. Poll the port file for the OS-assigned loopback port.
 *   3. Start browser\Supermium\chrome.exe --app=http://127.0.0.1:<port>/
 *   4. Wrap the browser window in a native Win32 frame so the system draws
 *      the title bar, border, icon and resize handles.
 *   5. When the browser exits, terminate the local service and remove the port file.
 *
 * No CRT: static MSVC CRT imports APIs missing on XP (Fls family and
 * InitializeCriticalSectionEx). This file only uses Win32 APIs and is built with
 * /NODEFAULTLIB /ENTRY:compat_main /GS-. Keep this file ASCII-only.
 */
#include <windows.h>

/** Chromium window shadow margin; shift it outside the visible client area. */
#define CHROME_BORDER 8
/** Hide Chromium's self-drawn title bar without exposing it below the native caption. */
#define TOP_GAP 8
#define CAP_PAD 2
/** Extra visible space below the native caption so fixed top bars are not clipped. */
#ifndef TOP_CONTENT_PAD
#define TOP_CONTENT_PAD 3
#endif
/* XP 的 winuser.h (_WIN32_WINNT=0x0501) 未定义水平滚轮消息 */
#ifndef WM_MOUSEHWHEEL
#define WM_MOUSEHWHEEL 0x020E
#endif

/* Default/minimum client size comes from src-tauri/tauri.conf.json via build-compat.mjs. */
#ifndef WIN_DEFAULT_W
#define WIN_DEFAULT_W 1000
#endif
#ifndef WIN_DEFAULT_H
#define WIN_DEFAULT_H 600
#endif
#ifndef WIN_MIN_W
#define WIN_MIN_W 345
#endif
#ifndef WIN_MIN_H
#define WIN_MIN_H 475
#endif

static HWND g_child = NULL;
static HWND g_frame = NULL;
static DWORD g_browser_pid = 0;
static char g_frame_class[] = "HiwaraCompatFrame";
static char g_frame_title[] = "Hiwara";

/* Chromium's HTML Fullscreen API resizes/repositions the embedded WebView
   child as if it were a top-level window. Track that state so the native
   frame can follow it and restore child geometry on exit. */
static int g_fullscreen = 0;
static RECT g_saved_frame_rect;
static LONG g_saved_frame_style = 0;
static LONG g_saved_frame_exstyle = 0;

/* Unicode escapes keep this source ASCII-only. */
static const wchar_t *g_compat_notice =
    L"\u5F53\u524D\u8FD0\u884C\u7684\u662F\u517C\u5BB9\u7248\uFF08\u9762\u5411 Windows XP / Vista / 7\uFF09\u3002\n"
    L"\u68C0\u6D4B\u5230\u4F60\u4F7F\u7528\u7684\u662F Windows 10 \u6216\u66F4\u9AD8\u7248\u672C\uFF0C\u5EFA\u8BAE\u6539\u7528\u901A\u7528\u7248\u4EE5\u83B7\u5F97\u5B8C\u6574\u4F53\u9A8C\u3002";
static const wchar_t *g_compat_notice_title =
    L"Hiwara \u517C\u5BB9\u7248\u63D0\u793A";

static void xp_zero(void *p, size_t n) {
    volatile unsigned char *b = (volatile unsigned char *)p;
    while (n--) *b++ = 0;
}

static size_t xp_len(const char *s) {
    size_t n = 0;
    while (s[n] != '\0') n++;
    return n;
}

static void xp_copy(char *dst, const char *src) {
    size_t i = 0;
    while (src[i] != '\0') { dst[i] = src[i]; i++; }
    dst[i] = '\0';
}

static void xp_cat(char *dst, const char *src) {
    xp_copy(dst + xp_len(dst), src);
}

static void xp_ch(char *dst, size_t i, char c) {
    dst[i] = c;
    dst[i + 1] = '\0';
}

static void xp_append_uint(char *dst, unsigned long v) {
    char tmp[16];
    size_t n = 0;
    size_t i;
    if (v == 0) { xp_cat(dst, "0"); return; }
    while (v > 0 && n < sizeof(tmp)) { tmp[n++] = (char)('0' + (v % 10)); v /= 10; }
    i = n;
    while (i > 0) xp_ch(dst, xp_len(dst), tmp[--i]);
}

static void make_path(char *dst, const char *dir, const char *name) {
    size_t n;
    xp_copy(dst, dir);
    n = xp_len(dst);
    if (n > 0 && dst[n - 1] != '\\') xp_ch(dst, n, '\\');
    xp_cat(dst, name);
}

static void quote_path(char *dst, const char *path) {
    xp_cat(dst, "\"");
    xp_cat(dst, path);
    xp_cat(dst, "\"");
}

static void fail(const char *msg) {
    MessageBoxA(NULL, msg, g_frame_title, MB_ICONERROR | MB_OK);
    ExitProcess(1);
}

static void get_app_dir(char *out, size_t cap) {
    DWORD n = GetModuleFileNameA(NULL, out, (DWORD)cap);
    DWORD i;
    if (n == 0 || n >= cap) fail("Cannot locate hiwara-desktop.exe path.");
    for (i = n; i > 0; i--) {
        if (out[i - 1] == '\\') { out[i - 1] = '\0'; return; }
    }
    fail("Cannot determine application directory.");
}

static unsigned long read_port(const char *path) {
    HANDLE h = CreateFileA(path, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE,
                           NULL, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
    char buf[32];
    DWORD read = 0;
    unsigned long value = 0;
    DWORD i;
    if (h == INVALID_HANDLE_VALUE) return 0;
    xp_zero(buf, sizeof(buf));
    if (!ReadFile(h, buf, (DWORD)sizeof(buf) - 1, &read, NULL)) read = 0;
    CloseHandle(h);
    for (i = 0; i < read; i++) {
        char c = buf[i];
        if (c >= '0' && c <= '9') value = value * 10 + (unsigned long)(c - '0');
        else if (value > 0) break;
    }
    return value;
}

static int process_alive(HANDLE h) {
    DWORD code = 0;
    if (!GetExitCodeProcess(h, &code)) return 1;
    return code == STILL_ACTIVE;
}

static int xp_equal(const char *a, const char *b) {
    while (*a && *b) {
        if (*a != *b) return 0;
        a++;
        b++;
    }
    return *a == *b;
}

static int caption_height(void) {
    RECT rc;
    rc.left = 0; rc.top = 0; rc.right = 0; rc.bottom = 0;
    AdjustWindowRectEx(&rc, WS_OVERLAPPEDWINDOW, FALSE, WS_EX_APPWINDOW);
    return -rc.top;
}

/* RtlGetVersion ignores compatibility manifests, so Win10+ is detected reliably
 * even though this launcher is patched to PE 5.1 for XP. */
static int is_win10_or_newer(void) {
    typedef struct {
        ULONG dwOSVersionInfoSize;
        ULONG dwMajorVersion;
        ULONG dwMinorVersion;
        ULONG dwBuildNumber;
        ULONG dwPlatformId;
        WCHAR szCSDVersion[128];
    } RTL_OSVERSIONINFOW_LOCAL;
    typedef LONG (WINAPI *RTL_GET_VERSION_PTR)(RTL_OSVERSIONINFOW_LOCAL *);
    static RTL_OSVERSIONINFOW_LOCAL vi;
    HMODULE ntdll;
    RTL_GET_VERSION_PTR rtl_get_version;
    ntdll = GetModuleHandleA("ntdll.dll");
    if (!ntdll) return 0;
    rtl_get_version = (RTL_GET_VERSION_PTR)GetProcAddress(ntdll, "RtlGetVersion");
    if (!rtl_get_version) return 0;
    xp_zero(&vi, sizeof(vi));
    vi.dwOSVersionInfoSize = sizeof(vi);
    if (rtl_get_version(&vi) != 0) return 0;
    return vi.dwMajorVersion >= 10 || (vi.dwMajorVersion == 6 && vi.dwMinorVersion >= 4);
}

static BOOL CALLBACK find_browser_window(HWND hwnd, LPARAM lparam) {
    static char cls[128];
    DWORD pid = 0;
    (void)lparam;
    if (!IsWindowVisible(hwnd)) return TRUE;
    GetWindowThreadProcessId(hwnd, &pid);
    if (pid != g_browser_pid) return TRUE;
    cls[0] = 0;
    GetClassNameA(hwnd, cls, (int)sizeof(cls));
    if (!xp_equal(cls, "Chrome_WidgetWin_1")) return TRUE;
    g_child = hwnd;
    return FALSE;
}

static void normalize_child_style(void) {
    long style;
    if (!g_child || !IsWindow(g_child)) return;
    style = GetWindowLongA(g_child, GWL_STYLE);
    style &= ~(WS_POPUP | WS_CAPTION | WS_THICKFRAME | WS_BORDER | WS_DLGFRAME |
               WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX);
    style |= WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN;
    SetWindowLongA(g_child, GWL_STYLE, style);
    style = GetWindowLongA(g_child, GWL_EXSTYLE);
    style &= ~(WS_EX_CLIENTEDGE | WS_EX_WINDOWEDGE | WS_EX_DLGMODALFRAME);
    SetWindowLongA(g_child, GWL_EXSTYLE, style);
}

static void position_child(int w, int h) {
    int cap = caption_height();
    if (!g_child || !IsWindow(g_child)) return;
    if (g_fullscreen) {
        /* Frame has no caption in fullscreen; let the WebView fill it completely. */
        SetWindowPos(g_child, NULL, 0, 0, w, h,
                     SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        return;
    }
    SetWindowPos(g_child, NULL, -CHROME_BORDER,
                 -(cap + CHROME_BORDER + CAP_PAD) + TOP_GAP + TOP_CONTENT_PAD,
                 w + 2 * CHROME_BORDER,
                 h + cap + 2 * CHROME_BORDER + CAP_PAD - TOP_GAP - TOP_CONTENT_PAD,
                 SWP_NOZORDER | SWP_NOACTIVATE);
}

static void enter_frame_fullscreen(void) {
    RECT rc;
    int sx, sy;
    if (!g_frame || !IsWindow(g_frame)) return;
    GetWindowRect(g_frame, &rc);
    g_saved_frame_rect = rc;
    g_saved_frame_style = GetWindowLongA(g_frame, GWL_STYLE);
    g_saved_frame_exstyle = GetWindowLongA(g_frame, GWL_EXSTYLE);
    sx = GetSystemMetrics(SM_CXSCREEN);
    sy = GetSystemMetrics(SM_CYSCREEN);
    g_fullscreen = 1;
    SetWindowLongA(g_frame, GWL_STYLE,
                   WS_POPUP | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN);
    SetWindowPos(g_frame, HWND_TOPMOST, 0, 0, sx, sy,
                 SWP_FRAMECHANGED | SWP_SHOWWINDOW | SWP_NOACTIVATE);
    position_child(sx, sy);
    SetForegroundWindow(g_frame);
}

static void exit_frame_fullscreen(void) {
    RECT cr;
    if (!g_frame || !IsWindow(g_frame)) return;
    g_fullscreen = 0;
    SetWindowLongA(g_frame, GWL_STYLE, g_saved_frame_style);
    SetWindowLongA(g_frame, GWL_EXSTYLE, g_saved_frame_exstyle);
    SetWindowPos(g_frame, HWND_NOTOPMOST,
                 g_saved_frame_rect.left, g_saved_frame_rect.top,
                 g_saved_frame_rect.right - g_saved_frame_rect.left,
                 g_saved_frame_rect.bottom - g_saved_frame_rect.top,
                 SWP_FRAMECHANGED | SWP_SHOWWINDOW | SWP_NOACTIVATE);
    /* Chromium restores the child at an offset from its old position;
       normalize its style and snap it back to the native frame client area. */
    normalize_child_style();
    GetClientRect(g_frame, &cr);
    position_child(cr.right, cr.bottom);
    SetForegroundWindow(g_frame);
}

static void sync_fullscreen_state(void) {
    RECT cr, fr, child;
    int sx, sy;
    if (!g_child || !IsWindow(g_child) || !g_frame || !IsWindow(g_frame)) return;
    sx = GetSystemMetrics(SM_CXSCREEN);
    sy = GetSystemMetrics(SM_CYSCREEN);
    GetClientRect(g_child, &cr);
    if (cr.right >= sx - 4 && cr.bottom >= sy - 4) {
        if (!g_fullscreen) enter_frame_fullscreen();
        return;
    }
    if (g_fullscreen) {
        exit_frame_fullscreen();
        return;
    }
    /* Guard against child geometry drift after an untracked fullscreen exit
       (frame size did not change, so WM_SIZE / position_child never ran). */
    GetWindowRect(g_frame, &fr);
    GetWindowRect(g_child, &child);
    if (child.left > fr.left + 4 || child.top > fr.top + 4) {
        GetClientRect(g_frame, &cr);
        position_child(cr.right, cr.bottom);
    }
}

/* app.ico contains native 16/24/32/48/64 frames. LoadImageA with cx=cy=0
   always picks the first entry (16x16), which Windows then upscales for the
   taskbar and Alt+Tab. Request an explicit DPI-matched size instead. */
static const int g_icon_sizes[] = { 16, 24, 32, 48, 64 };

static int system_dpi(void) {
    typedef UINT (WINAPI *GetDpiForSystem_fn)(void);
    HMODULE user32 = GetModuleHandleA("user32.dll");
    if (user32) {
        GetDpiForSystem_fn fn = (GetDpiForSystem_fn)GetProcAddress(user32, "GetDpiForSystem");
        if (fn) return (int)fn();
    }
    return 96;
}

static int pick_icon_size(int want) {
    int best = g_icon_sizes[0];
    int best_diff = 0x7fffffff;
    int i;
    for (i = 0; i < (int)(sizeof(g_icon_sizes) / sizeof(g_icon_sizes[0])); i++) {
        int s = g_icon_sizes[i];
        /* Prefer a native frame that is not smaller than the requested size. */
        int diff = s >= want ? s - want : (want - s) * 2;
        if (diff < best_diff) { best_diff = diff; best = s; }
    }
    return best;
}

static void frame_icon_path(char *buf, DWORD cap) {
    DWORD n = GetModuleFileNameA(NULL, buf, cap);
    DWORD i;
    if (n == 0 || n >= cap) { buf[0] = '\0'; return; }
    for (i = n; i > 0; i--) {
        if (buf[i - 1] == '\\') { buf[i - 1] = '\0'; break; }
    }
    xp_cat(buf, "\\app.ico");
}

static HICON load_frame_icon(const char *path, int size) {
    return (HICON)LoadImageA(NULL, path, IMAGE_ICON, size, size, LR_LOADFROMFILE);
}

static void set_frame_icon(HWND frame, HICON small_icon, HICON big_icon) {
    if (small_icon) SendMessageA(frame, WM_SETICON, ICON_SMALL, (LPARAM)small_icon);
    if (big_icon) SendMessageA(frame, WM_SETICON, ICON_BIG, (LPARAM)big_icon);
}

static LRESULT CALLBACK frame_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    switch (msg) {
    case WM_SIZE:
        position_child(LOWORD(lp), HIWORD(lp));
        return 0;
    case WM_GETMINMAXINFO: {
        MINMAXINFO *mm = (MINMAXINFO *)lp;
        RECT rc;
        rc.left = 0; rc.top = 0; rc.right = WIN_MIN_W; rc.bottom = WIN_MIN_H;
        AdjustWindowRectEx(&rc, WS_OVERLAPPEDWINDOW, FALSE, WS_EX_APPWINDOW);
        mm->ptMinTrackSize.x = rc.right - rc.left;
        mm->ptMinTrackSize.y = rc.bottom - rc.top;
        return 0;
    }
    case WM_SETFOCUS:
        /* 原生 frame 收到键盘焦点时立刻转给嵌入的 Supermium 子窗口。
           子窗口属于浏览器进程，需临时连接输入队列才能跨线程 SetFocus。
           否则点击后 DOM 焦点已在输入框，Win32 键盘焦点却留在 frame，
           键入会全部丢失（与 bilibili-download 的窗口宿主行为对齐）。 */
        if (g_child && IsWindow(g_child)) {
            DWORD child_tid = GetWindowThreadProcessId(g_child, NULL);
            DWORD self_tid = GetCurrentThreadId();
            if (child_tid && child_tid != self_tid && AttachThreadInput(self_tid, child_tid, TRUE)) {
                SetFocus(g_child);
                AttachThreadInput(self_tid, child_tid, FALSE);
            } else {
                SetFocus(g_child);
            }
        }
        return 0;
    case WM_MOUSEWHEEL:
    case WM_MOUSEHWHEEL:
        /* 原生外壳持有焦点时，滚轮消息只送到 frame；
           转发到嵌入的 Supermium 子窗口消息队列，否则页面滚动失效。 */
        if (g_child && IsWindow(g_child)) {
            PostMessageA(g_child, msg, wp, lp);
            return 0;
        }
        return DefWindowProcA(hwnd, msg, wp, lp);
    case WM_CLOSE:
        if (g_child && IsWindow(g_child)) PostMessageA(g_child, WM_CLOSE, 0, 0);
        DestroyWindow(hwnd);
        return 0;
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    default:
        return DefWindowProcA(hwnd, msg, wp, lp);
    }
}

static void create_native_frame(void) {
    static WNDCLASSEXA wc;
    static RECT rc;
    static RECT cr;
    char icon_path[MAX_PATH];
    HICON icon_small, icon_big;
    int dpi, small_size, big_size;
    DWORD waited = 0;
    int fx, fy, fw, fh;

    g_child = NULL;
    while (waited < 15000) {
        EnumWindows(find_browser_window, 0);
        if (g_child) break;
        Sleep(100);
        waited += 100;
    }
    if (!g_child) fail("Supermium app window was not found.");

    frame_icon_path(icon_path, (DWORD)sizeof(icon_path));
    dpi = system_dpi();
    small_size = pick_icon_size(16 * dpi / 96);
    big_size = pick_icon_size(32 * dpi / 96);
    icon_small = load_frame_icon(icon_path, small_size);
    icon_big = load_frame_icon(icon_path, big_size);

    xp_zero(&wc, sizeof(wc));
    wc.cbSize = sizeof(wc);
    wc.lpfnWndProc = frame_proc;
    wc.hInstance = GetModuleHandleA(NULL);
    wc.lpszClassName = g_frame_class;
    wc.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1);
    wc.hIcon = icon_big;
    wc.hIconSm = icon_small;
    if (!RegisterClassExA(&wc)) fail("Cannot register native window class.");

    /* Client area matches tauri.conf.json app.windows[0].width x height. */
    rc.left = 0; rc.top = 0; rc.right = WIN_DEFAULT_W; rc.bottom = WIN_DEFAULT_H;
    AdjustWindowRectEx(&rc, WS_OVERLAPPEDWINDOW, FALSE, WS_EX_APPWINDOW);
    fw = rc.right - rc.left;
    fh = rc.bottom - rc.top;
    fx = (GetSystemMetrics(SM_CXSCREEN) - fw) / 2;
    fy = (GetSystemMetrics(SM_CYSCREEN) - fh) / 2;
    if (fx < 0) fx = 0;
    if (fy < 0) fy = 0;
    g_frame = CreateWindowExA(WS_EX_APPWINDOW, g_frame_class, g_frame_title,
                              WS_OVERLAPPEDWINDOW,
                              fx, fy, fw, fh,
                              NULL, NULL, wc.hInstance, NULL);
    if (!g_frame) fail("Cannot create native application window.");
    set_frame_icon(g_frame, icon_small, icon_big);

    normalize_child_style();
    SetParent(g_child, g_frame);

    GetClientRect(g_frame, &cr);
    position_child(cr.right, cr.bottom);
    ShowWindow(g_frame, SW_SHOW);
    UpdateWindow(g_frame);
    SetForegroundWindow(g_frame);
}

/* Large buffers are static: /NODEFAULTLIB builds have no __chkstk helper. */
static char appdir[MAX_PATH];
static char service[MAX_PATH];
static char browser[MAX_PATH];
static char userdata[MAX_PATH];
static char tempdir[MAX_PATH];
static char portfile[MAX_PATH];
static char cmd[4096];
static char url[80];

void compat_main(void) {
    DWORD temp_len;
    STARTUPINFOA si;
    PROCESS_INFORMATION svc_pi;
    PROCESS_INFORMATION browser_pi;
    static MSG msg;
    unsigned long port = 0;
    DWORD waited = 0;

    if (is_win10_or_newer()) {
        MessageBoxW(NULL, g_compat_notice, g_compat_notice_title,
                    MB_ICONINFORMATION | MB_OK);
    }

    get_app_dir(appdir, sizeof(appdir));
    make_path(service, appdir, "hiwara-compat.exe");
    make_path(browser, appdir, "browser\\Supermium\\chrome.exe");
    /* Same profile location as the Rust service (and the previous XP-verified build). */
    {
        DWORD udlen = GetEnvironmentVariableA("LOCALAPPDATA", userdata, (DWORD)sizeof(userdata));
        if (udlen == 0 || udlen >= sizeof(userdata)) {
            udlen = GetEnvironmentVariableA("APPDATA", userdata, (DWORD)sizeof(userdata));
        }
        if (udlen == 0 || udlen >= sizeof(userdata)) {
            xp_copy(userdata, appdir);
        }
        xp_cat(userdata, "\\com.qisato.hiwara\\webview");
    }
    CreateDirectoryA(userdata, NULL);

    if (GetFileAttributesA(service) == INVALID_FILE_ATTRIBUTES) {
        fail("hiwara-compat.exe not found. Please keep all files in the same folder.");
    }
    if (GetFileAttributesA(browser) == INVALID_FILE_ATTRIBUTES) {
        fail("Supermium not found. Please restore the browser folder.");
    }

    temp_len = GetTempPathA((DWORD)sizeof(tempdir), tempdir);
    if (temp_len == 0 || temp_len >= sizeof(tempdir)) fail("Cannot obtain temp directory.");
    xp_zero(portfile, sizeof(portfile));
    xp_copy(portfile, tempdir);
    {
        size_t n = xp_len(portfile);
        if (n > 0 && portfile[n - 1] != '\\') xp_ch(portfile, n, '\\');
    }
    xp_cat(portfile, "hiwara-compat-");
    xp_append_uint(portfile, (unsigned long)GetCurrentProcessId());
    xp_cat(portfile, ".port");
    DeleteFileA(portfile);

    xp_zero(&si, sizeof(si));
    si.cb = sizeof(si);
    si.dwFlags = STARTF_USESHOWWINDOW;
    si.wShowWindow = SW_HIDE;

    xp_zero(&svc_pi, sizeof(svc_pi));
    xp_zero(cmd, sizeof(cmd));
    quote_path(cmd, service);
    xp_cat(cmd, " --serve-local --port 0 --port-file ");
    quote_path(cmd, portfile);
    if (!CreateProcessA(service, cmd, NULL, NULL, FALSE, CREATE_NO_WINDOW,
                        NULL, appdir, &si, &svc_pi)) {
        fail("Failed to start hiwara-compat.exe local service.");
    }

    while (waited < 30000) {
        port = read_port(portfile);
        if (port > 0 && port <= 65535) break;
        if (!process_alive(svc_pi.hProcess)) {
            TerminateProcess(svc_pi.hProcess, 1);
            CloseHandle(svc_pi.hThread);
            CloseHandle(svc_pi.hProcess);
            fail("hiwara-compat.exe exited before the local service was ready.");
        }
        Sleep(100);
        waited += 100;
    }
    if (port == 0 || port > 65535) {
        TerminateProcess(svc_pi.hProcess, 1);
        CloseHandle(svc_pi.hThread);
        CloseHandle(svc_pi.hProcess);
        fail("Timed out waiting for the local service port.");
    }

    xp_zero(url, sizeof(url));
    xp_cat(url, "http://127.0.0.1:");
    xp_append_uint(url, port);
    xp_cat(url, "/");

    xp_zero(&browser_pi, sizeof(browser_pi));
    xp_zero(cmd, sizeof(cmd));
    quote_path(cmd, browser);
    xp_cat(cmd, " --app=");
    quote_path(cmd, url);
    xp_cat(cmd, " --no-first-run --no-default-browser-check --no-sandbox --disable-gpu");
    xp_cat(cmd, " --no-proxy-server --disable-extensions --disable-translate");
    xp_cat(cmd, " --disable-component-extensions-with-background-pages --disable-component-update");
    xp_cat(cmd, " --disable-default-apps --disable-background-networking --disable-sync");
    xp_cat(cmd, " --disable-client-side-phishing-detection --disable-domain-reliability");
    xp_cat(cmd, " --disable-breakpad --metrics-recording-only");
    xp_cat(cmd, " --disable-features=Translate,TranslateUI,TranslateSubFrame,OfferTranslate,TranslateBubble,TranslateBranching,OptimizationHints,MediaRouter,ChromeWhatsNewUI,AutofillServerCommunication,CalculateNativeWinOcclusion");
    xp_cat(cmd, " --disable-renderer-backgrounding --disable-background-timer-throttling --disable-backgrounding-occluded-windows");
    xp_cat(cmd, " --user-data-dir=");
    quote_path(cmd, userdata);
    xp_cat(cmd, " --lang=zh-CN --window-size=");
    xp_append_uint(cmd, (unsigned long)WIN_DEFAULT_W);
    xp_ch(cmd, xp_len(cmd), ',');
    xp_append_uint(cmd, (unsigned long)WIN_DEFAULT_H);
    {
        char cdp[16];
        DWORD n = GetEnvironmentVariableA("HIWARA_CDP_PORT", cdp, sizeof(cdp));
        if (n > 0 && n < sizeof(cdp)) {
            xp_cat(cmd, " --remote-debugging-port=");
            xp_cat(cmd, cdp);
            xp_cat(cmd, " --remote-debugging-address=0.0.0.0");
        }
    }
    /* Supermium 150 的 V8 JIT 在 Win10+ 上加载 Hiwara 前端会触发渲染进程
       STATUS_STACK_BUFFER_OVERRUN（__fastfail）。仅在该系统分支禁用 JIT，
       XP / Vista / 7 保持原有启动参数与性能。 */
    if (is_win10_or_newer()) {
        xp_cat(cmd, " --js-flags=--jitless");
    }

    xp_zero(&si, sizeof(si));
    si.cb = sizeof(si);
    if (!CreateProcessA(browser, cmd, NULL, NULL, FALSE, 0,
                        NULL, appdir, &si, &browser_pi)) {
        TerminateProcess(svc_pi.hProcess, 1);
        CloseHandle(svc_pi.hThread);
        CloseHandle(svc_pi.hProcess);
        fail("Failed to start Supermium browser.");
    }

    g_browser_pid = browser_pi.dwProcessId;
    create_native_frame();

    for (;;) {
        while (PeekMessageA(&msg, NULL, 0, 0, PM_REMOVE)) {
            if (msg.message == WM_QUIT) break;
            TranslateMessage(&msg);
            DispatchMessageA(&msg);
        }
        if (msg.message == WM_QUIT) break;
        sync_fullscreen_state();
        if (!process_alive(browser_pi.hProcess) || !IsWindow(g_frame)) break;
        Sleep(10);
    }

    if (g_frame && IsWindow(g_frame)) DestroyWindow(g_frame);
    if (process_alive(browser_pi.hProcess)) {
        TerminateProcess(browser_pi.hProcess, 0);
    }
    TerminateProcess(svc_pi.hProcess, 0);
    CloseHandle(browser_pi.hThread);
    CloseHandle(browser_pi.hProcess);
    CloseHandle(svc_pi.hThread);
    CloseHandle(svc_pi.hProcess);
    DeleteFileA(portfile);
    ExitProcess(0);
}
