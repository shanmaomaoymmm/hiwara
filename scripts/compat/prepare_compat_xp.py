#!/usr/bin/env python3
"""为 x86 老版 Windows 兼容宿主生成 XP 垫片 bx.dll 并改写 PE 导入表。

流程：
  1. 读取已过 Win7 修补的 x86 exe 导入表；
  2. 为重定向到 bx.dll 的全部函数生成 .def（XP 缺失函数用 C 实现，其余转发回原 DLL）；
  3. 用 mingw32 gcc 编译 hiwara_compat_xp.c 为 bx.dll；
  4. 将 kernel32/advapi32/ntdll/bcrypt/ktmw32 导入描述符改写为 bx.dll，并降低 PE 子系统版本到 5.1。

用法：python prepare_compat_xp.py <x86 exe>
"""
from __future__ import annotations

import struct
import subprocess
import sys
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
MINGW32 = Path(r'C:\msys64\mingw32\bin')
GCC = MINGW32 / 'i686-w64-mingw32-gcc.exe'

# hiwara_compat_xp.c 中实现的 XP 缺失 API；键为导出名，值为 C 符号名（相同可省略）
IMPLEMENTED: dict[str, str] = {
    'ProcessPrng': 'ProcessPrng',
    'BCryptGenRandom': 'BCryptGenRandom',
    'WaitOnAddress': 'WaitOnAddress',
    'WakeByAddressAll': 'WakeByAddressAll',
    'WakeByAddressSingle': 'WakeByAddressSingle',
    'FlsAlloc': 'xp_FlsAlloc',
    'FlsFree': 'xp_FlsFree',
    'FlsGetValue': 'xp_FlsGetValue',
    'FlsSetValue': 'xp_FlsSetValue',
    'InitOnceBeginInitialize': 'InitOnceBeginInitialize',
    'InitOnceComplete': 'InitOnceComplete',
    'CompareStringOrdinal': 'CompareStringOrdinal',
    'CancelIoEx': 'CancelIoEx',
    'GetFinalPathNameByHandleW': 'GetFinalPathNameByHandleW',
    'GetQueuedCompletionStatusEx': 'GetQueuedCompletionStatusEx',
    'CreateWaitableTimerExW': 'CreateWaitableTimerExW',
    'SHGetKnownFolderPath': 'SHGetKnownFolderPath',
    'NtCancelIoFileEx': 'NtCancelIoFileEx',
    'SetFileCompletionNotificationModes': 'SetFileCompletionNotificationModes',
    'SetFileInformationByHandle': 'SetFileInformationByHandle',
    'GetFileInformationByHandleEx': 'GetFileInformationByHandleEx',
    'IsThreadAFiber': 'xp_IsThreadAFiber',
    'InitializeCriticalSectionEx': 'xp_InitCSEx',
    'SetThreadStackGuarantee': 'xp_SetStackGuarantee',
    'GetProcessGroupAffinity': 'GetProcessGroupAffinity',
    'GetThreadGroupAffinity': 'GetThreadGroupAffinity',
    'GetTickCount64': 'GetTickCount64',
    'CreateSymbolicLinkW': 'CreateSymbolicLinkW',
    'InitializeProcThreadAttributeList': 'InitializeProcThreadAttributeList',
    'UpdateProcThreadAttribute': 'UpdateProcThreadAttribute',
    'DeleteProcThreadAttributeList': 'DeleteProcThreadAttributeList',
    'RegCreateKeyTransactedW': 'RegCreateKeyTransactedW',
    'RegOpenKeyTransactedW': 'RegOpenKeyTransactedW',
    'GetHostNameW': 'GetHostNameW',
    'RoOriginateErrorW': 'RoOriginateErrorW',
    'WSAPoll': 'WSAPoll',
    'WSASendMsg': 'WSASendMsg',
    'CreateTransaction': 'CreateTransaction',
    'CommitTransaction': 'CommitTransaction',
}

# 需要重定向到 bx.dll 的 DLL（均为 XP 缺失部分入口点的系统 DLL）
REDIRECT = {
    'kernel32.dll', 'advapi32.dll', 'ntdll.dll', 'bcrypt.dll',
    'bcryptprimitives.dll', 'ktmw32.dll', 'shell32.dll', 'ole32.dll',
    'ws2_32.dll', 'api-ms-win-core-synch-l1-2-0.dll',
    'api-ms-win-core-winrt-error-l1-1-0.dll',
    'bx.dll',
}


def u16(buf: bytes, off: int) -> int:
    return struct.unpack_from('<H', buf, off)[0]


def u32(buf: bytes, off: int) -> int:
    return struct.unpack_from('<I', buf, off)[0]


def parse_imports(buf: bytes):
    pe = u32(buf, 0x3C)
    nsec = u16(buf, pe + 6)
    opt = pe + 24
    imp_rva = u32(buf, opt + 96 + 8)
    sec_off = opt + u16(buf, pe + 20)
    secs = []
    for i in range(nsec):
        o = sec_off + i * 40
        secs.append((u32(buf, o + 12), u32(buf, o + 8), u32(buf, o + 20), u32(buf, o + 16)))

    def rva2off(r: int) -> int | None:
        for va, vs, rp, rs in secs:
            if va <= r < va + max(vs, rs):
                d = r - va
                if d < rs:
                    return rp + d
        return None

    def cstr(off: int) -> bytes:
        return bytes(buf[off:buf.find(b'\0', off)])

    imports: list[tuple[str, str]] = []
    o = rva2off(imp_rva)
    assert o is not None
    for _ in range(4096):
        oft, _, _, name_rva, ft = struct.unpack_from('<IIIII', buf, o)
        if oft == 0 and name_rva == 0 and ft == 0:
            break
        dll_off = rva2off(name_rva)
        if dll_off is None:
            o += 20
            continue
        dll = cstr(dll_off).decode('ascii', 'replace')
        t = rva2off(oft or ft)
        if t is not None:
            for _ in range(4096):
                v = u32(buf, t)
                if v == 0:
                    break
                if not (v >> 31):
                    fn = cstr(rva2off(v) + 2).decode('ascii', 'replace')
                    imports.append((dll, fn))
                t += 4
        o += 20
    return imports


def main() -> int:
    exe = Path(sys.argv[1]).resolve()
    # 导入表可能已经历 Win7 / XP 改写，DLL 归属不再是原始系统库。
    # 优先读取 Win7 修补前的 .prewin7 原始备份，才能生成正确的转发目标。
    source = exe
    for candidate in (
        exe.with_suffix(exe.suffix + '.orig'),
        exe.with_suffix(exe.suffix + '.prewin7'),
        exe.with_suffix(exe.suffix + '.xpbak'),
    ):
        if candidate.exists():
            source = candidate
            break
    imports = parse_imports(source.read_bytes())
    exports: dict[str, str] = {}
    for dll, fn in imports:
        low = dll.lower()
        if low not in REDIRECT:
            continue
        if fn in IMPLEMENTED:
            sym = IMPLEMENTED[fn]
            exports[fn] = fn if sym == fn else f'{fn}={sym}'
        else:
            # 转发回 XP 已存在的原系统 DLL；bx.dll 自身导入来自 ws2_32，
            # api-ms-win-* 在 XP 上不存在，统一转到 kernel32。
            if low == 'bx.dll':
                origin = 'ws2_32'
            elif low.startswith('api-ms-win-'):
                origin = 'kernel32'
            else:
                origin = dll[:-4] if dll.lower().endswith('.dll') else dll
            exports[fn] = f'{fn}={origin}.{fn}'

    def_path = SCRIPT_DIR / 'bx_x86.def'
    def_path.write_text(
        'LIBRARY bx\nEXPORTS\n' + ''.join(f'  {v}\n' for _, v in sorted(exports.items())),
        encoding='ascii',
    )
    bx_dll = SCRIPT_DIR / 'bx_x86.dll'
    # 用 MSVC /NODEFAULTLIB /GS- 构建：不链接 CRT、不引入栈保护，避免 XP 上
    # __stack_chk_fail / Fls* 等依赖导致加载或运行期崩溃。
    subprocess.run([str(SCRIPT_DIR / 'build-xp-shim.bat'), str(bx_dll)], check=True)
    subprocess.run([sys.executable, str(SCRIPT_DIR / 'patch_pe_xp.py'), str(exe)], check=True)
    print(f'[prepare-xp] {bx_dll.name} 已编译（{len(exports)} 导出），{exe.name} 已改写')
    return 0


if __name__ == '__main__':
    sys.exit(main())
