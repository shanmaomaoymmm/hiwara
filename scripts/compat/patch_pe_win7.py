#!/usr/bin/env python3
"""把 Windows 可执行文件里 Win8+ 的静态导入改到 hiwara_compat.dll（Vista/Win7 兼容）。

Rust std 会静态导入：
  - bcryptprimitives.dll!ProcessPrng                       (Win10+)
  - api-ms-win-core-synch-l1-2-0.dll!WaitOnAddress 等      (Win8+)
  - api-ms-win-core-winrt-error-l1-1-0.dll!RoOriginateErrorW (Win8+)
  - KERNEL32.dll!GetSystemTimePreciseAsFileTime            (Win8+)

本脚本在构建后原地改写导入描述符名与 Hint/Name 字符串（新名 <= 旧名长度），
不移动任何结构、不改 RVA：
  bcryptprimitives.dll / api-ms-win-core-synch-l1-2-0.dll /
  api-ms-win-core-winrt-error-l1-1-0.dll  -> hiwara_compat.dll
  GetSystemTimePreciseAsFileTime          -> GetSystemTimeAsFileTime (Win7 自带)

用法：python patch_pe_win7.py <exe> [--check]
"""
from __future__ import annotations

import shutil
import struct
import sys
from pathlib import Path

SHIM = b"bx.dll"
DLL_RENAMES: dict[bytes, bytes] = {
    b"bcryptprimitives.dll": SHIM,
    b"api-ms-win-core-synch-l1-2-0.dll": SHIM,
    b"api-ms-win-core-winrt-error-l1-1-0.dll": SHIM,
    # ws2_32.dll 的 GetHostNameW 为 Win10+ API，由 shim 转发其余函数并实现它
    b"ws2_32.dll": SHIM,
}
FUNC_RENAMES: dict[bytes, bytes] = {
    b"GetSystemTimePreciseAsFileTime": b"GetSystemTimeAsFileTime",
}
MAX_IMPORTS = 4096


def u16(buf: bytes, off: int) -> int:
    return struct.unpack_from("<H", buf, off)[0]


def u32(buf: bytes, off: int) -> int:
    return struct.unpack_from("<I", buf, off)[0]


def u64(buf: bytes, off: int) -> int:
    return struct.unpack_from("<Q", buf, off)[0]


def rva_to_off(rva: int, sections: list[tuple[int, int, int, int]]) -> int | None:
    for va, vsize, raw_ptr, raw_size in sections:
        if va <= rva < va + max(vsize, raw_size):
            delta = rva - va
            if delta < raw_size:
                return raw_ptr + delta
    return None


def parse_pe(buf: bytes):
    if buf[:2] != b"MZ":
        raise ValueError("不是 PE 文件")
    pe_off = u32(buf, 0x3C)
    if buf[pe_off:pe_off + 4] != b"PE\0\0":
        raise ValueError("缺少 PE 签名")
    coff = pe_off + 4
    num_sections = u16(buf, coff + 2)
    size_opt = u16(buf, coff + 16)
    opt = coff + 20
    magic = u16(buf, opt)
    if magic == 0x20B:
        is64, dd_off, thunk_size, ordinal_flag = True, opt + 112, 8, 1 << 63
    elif magic == 0x10B:
        is64, dd_off, thunk_size, ordinal_flag = False, opt + 96, 4, 1 << 31
    else:
        raise ValueError(f"未知 PE 类型 0x{magic:x}")
    import_rva = u32(buf, dd_off + 8)
    sec_off = opt + size_opt
    sections = []
    for i in range(num_sections):
        o = sec_off + i * 40
        sections.append((u32(buf, o + 12), u32(buf, o + 8), u32(buf, o + 20), u32(buf, o + 16)))
    return is64, thunk_size, ordinal_flag, import_rva, sections


def patch(path: Path, check_only: bool) -> bool:
    buf = bytearray(path.read_bytes())
    is64, thunk_size, ordinal_flag, import_rva, sections = parse_pe(buf)
    desc_off = rva_to_off(import_rva, sections)
    if desc_off is None:
        raise ValueError("导入表 RVA 无法映射")

    edits: list[tuple[int, bytes, str]] = []

    def cstr(off: int) -> bytes:
        end = buf.find(b"\0", off)
        if end < 0:
            raise ValueError("缺少字符串结束符")
        return bytes(buf[off:end])

    for i in range(MAX_IMPORTS):
        d = desc_off + i * 20
        orig_thunk, _, _, name_rva, first_thunk = struct.unpack_from("<IIIII", buf, d)
        if orig_thunk == 0 and name_rva == 0 and first_thunk == 0:
            break
        dll_off = rva_to_off(name_rva, sections)
        if dll_off is None:
            continue
        dll_name = cstr(dll_off)
        new_dll = DLL_RENAMES.get(dll_name.lower())
        if new_dll and len(new_dll) <= len(dll_name):
            edits.append((dll_off, new_dll + b"\0" * (len(dll_name) - len(new_dll)), f"DLL {dll_name.decode()} -> {new_dll.decode()}"))

        lookup_off = rva_to_off(orig_thunk or first_thunk, sections)
        if lookup_off is None:
            continue
        for j in range(MAX_IMPORTS):
            t = u64(buf, lookup_off + j * thunk_size) if is64 else u32(buf, lookup_off + j * thunk_size)
            if t == 0:
                break
            if t & ordinal_flag:
                continue
            hn_off = rva_to_off(t, sections)
            if hn_off is None:
                continue
            fname = cstr(hn_off + 2)
            new_fn = FUNC_RENAMES.get(fname)
            if new_fn and len(new_fn) <= len(fname):
                edits.append((hn_off + 2, new_fn + b"\0" * (len(fname) - len(new_fn)), f"FUNC [{dll_name.decode()}] {fname.decode()} -> {new_fn.decode()}"))
                edits.append((hn_off, struct.pack("<H", 0), "HINT=0"))

    if not edits:
        print(f"[{path.name}] 无需改写")
        return False
    print(f"[{path.name}] 计划改写 {len(edits)} 处:")
    for off, blob, label in edits:
        print(f"  0x{off:08X}  {label}")
    if check_only:
        return True
    for off, blob, _ in edits:
        if off + len(blob) > len(buf):
            raise ValueError("越界")
        buf[off:off + len(blob)] = blob
    bak = path.with_suffix(path.suffix + ".prewin7")
    if not bak.exists():
        shutil.copy2(path, bak)
    # cargo 的 bin 产物可能是 deps 缓存的硬链接；原地写会污染缓存，
    # 必须写新文件再原子替换，保持 cargo 里的原始链接产物干净。
    import os
    tmp = path.with_suffix(path.suffix + ".patched")
    tmp.write_bytes(buf)
    os.replace(tmp, path)
    print(f"[{path.name}] 已改写")
    return True


if __name__ == "__main__":
    args = [a for a in sys.argv[1:] if a != "--check"]
    if not args:
        print("用法: python patch_pe_win7.py <exe> [--check]")
        sys.exit(1)
    patch(Path(args[0]), "--check" in sys.argv[1:])
