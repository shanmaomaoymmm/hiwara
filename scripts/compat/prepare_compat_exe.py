#!/usr/bin/env python3
"""为老版 Windows 兼容宿主编译 bx.dll 垫片并改写 PE 导入表。

用法：python prepare_compat_exe.py <exe路径> <x64|x86>
"""
from __future__ import annotations

import struct
import subprocess
import sys
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
MINGW = {
    'x64': Path(r'C:\msys64\mingw64\bin'),
    'x86': Path(r'C:\msys64\mingw32\bin'),
}
THUNK64 = 8
ORDINAL64 = 1 << 63
THUNK32 = 4
ORDINAL32 = 1 << 31


def u16(buf: bytes, off: int) -> int:
    return struct.unpack_from('<H', buf, off)[0]


def u32(buf: bytes, off: int) -> int:
    return struct.unpack_from('<I', buf, off)[0]


def u64(buf: bytes, off: int) -> int:
    return struct.unpack_from('<Q', buf, off)[0]


def parse_imports(buf: bytes):
    pe = u32(buf, 0x3C)
    nsec = u16(buf, pe + 6)
    opt = pe + 24
    magic = u16(buf, opt)
    is64 = magic == 0x20B
    dd = opt + (112 if is64 else 96)
    imp_rva = u32(buf, dd + 8)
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
        end = buf.find(b'\0', off)
        return bytes(buf[off:end])

    ts = THUNK64 if is64 else THUNK32
    of = ORDINAL64 if is64 else ORDINAL32
    imports: list[tuple[bytes, list[bytes]]] = []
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
        dll = cstr(dll_off)
        t = rva2off(oft or ft)
        funcs: list[bytes] = []
        if t is not None:
            for _ in range(4096):
                v = u64(buf, t) if is64 else u32(buf, t)
                if v == 0:
                    break
                if not (v & of):
                    hn = rva2off(v)
                    if hn is not None:
                        funcs.append(cstr(hn + 2))
                t += ts
        imports.append((dll, funcs))
        o += 20
    return imports


def main() -> int:
    exe = Path(sys.argv[1]).resolve()
    arch = sys.argv[2]
    bindir = MINGW[arch]
    gcc = bindir / ('x86_64-w64-mingw32-gcc.exe' if arch == 'x64' else 'i686-w64-mingw32-gcc.exe')
    imports = parse_imports(exe.read_bytes())
    ws2 = sorted({f.decode('ascii') for dll, funcs in imports if dll.lower() == b'ws2_32.dll' for f in funcs if f != b'GetHostNameW'})
    def_path = SCRIPT_DIR / f'bx_{arch}.def'
    def_path.write_text(
        'LIBRARY bx\nEXPORTS\n' + ''.join(f'  {fn}=ws2_32.{fn}\n' for fn in ws2),
        encoding='ascii',
    )
    bx_dll = SCRIPT_DIR / f'bx_{arch}.dll'
    import os
    env = dict(os.environ)
    env['PATH'] = str(bindir) + ';' + env.get('PATH', '')
    subprocess.run(
        [str(gcc), '-O2', '-shared', '-o', str(bx_dll), str(SCRIPT_DIR / 'hiwara_compat.c'), str(def_path), '-lws2_32'],
        check=True, env=env,
    )
    subprocess.run([sys.executable, str(SCRIPT_DIR / 'patch_pe_win7.py'), str(exe)], check=True)
    print(f'[prepare] {bx_dll.name} 已编译，{exe.name} 已改写')
    return 0


if __name__ == '__main__':
    sys.exit(main())
