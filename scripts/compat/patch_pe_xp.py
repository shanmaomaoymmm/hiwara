#!/usr/bin/env python3
"""XP 兼容：把 CLI 的系统 DLL 导入描述符名原地改写为 bx.dll。

与 win7-compat/patch_pe.py 同源（构建后导入表字符串原地改写，不改 Rust 源码、
不降工具链），但目标不同：
  - Win7 patch 把 Win8+ 导入改到 bili_compat.dll（补 Win8+ API）；
  - 本脚本在已打过 Win7 patch 的 x86 CLI 上，把下列 DLL 描述符统一改成 bx.dll：
      kernel32.dll / KERNEL32.dll / bcrypt.dll / shell32.dll /
      ntdll.dll / bili_compat.dll / ole32.dll / ADVAPI32.dll 等
    bx.dll 用 .def forwarder 转发 XP 已有函数、C 实现 XP 缺失的 22 个函数。

改写规则：新名必须 <= 旧名长度（用 \0 截断），不移动任何结构、不改任何 RVA。
因此短名统一用 "bx.dll"（6 字节），对上面所有 DLL 名都更短。

同时把 PE MajorOperatingSystemVersion / MajorSubsystemVersion 从 6.0 降到 5.1，
避免 XP 加载器因子系统版本拒载（保险措施，主因仍是 IAT 入口点）。

用法：
  python patch_pe_xp.py <exe>              # 就地改写，生成 <exe>.xpbak 备份
  python patch_pe_xp.py --check <exe>      # 只报告将要做的改写
  python patch_pe_xp.py --version-only <exe>  # 只降 PE 系统版本，不改导入描述符
"""
from __future__ import annotations

import shutil
import struct
import sys
from pathlib import Path

TARGET = b"bx.dll"

# 这些 DLL 的描述符名改写为 bx.dll。键为小写，匹配时按小写比较。
# 未列出的 DLL（ws2_32.dll / advapi32.dll 等 XP 全部函数都在）保持不动。
REDIRECT = {
    b"kernel32.dll",
    b"advapi32.dll",
    b"bcrypt.dll",
    b"bcryptprimitives.dll",
    b"combase.dll",
    b"shell32.dll",
    b"ntdll.dll",
    b"ole32.dll",
    b"ktmw32.dll",
}

MAX_IMPORTS = 4096


def u16(buf: bytes, off: int) -> int:
    return struct.unpack_from("<H", buf, off)[0]


def u32(buf: bytes, off: int) -> int:
    return struct.unpack_from("<I", buf, off)[0]


def rva_to_off(rva: int, sections: list[tuple[int, int, int, int]]) -> int | None:
    for va, vsize, raw_ptr, raw_size in sections:
        if va <= rva < va + max(vsize, raw_size):
            delta = rva - va
            if delta < raw_size:
                return raw_ptr + delta
    return None


def parse_pe(buf: bytes):
    if buf[:2] != b"MZ":
        raise ValueError("不是 PE 文件（缺少 MZ 头）")
    pe_off = u32(buf, 0x3C)
    if buf[pe_off : pe_off + 4] != b"PE\0\0":
        raise ValueError("不是 PE 文件（缺少 PE 签名）")
    coff = pe_off + 4
    num_sections = u16(buf, coff + 2)
    size_opt = u16(buf, coff + 16)
    opt = coff + 20
    magic = u16(buf, opt)
    if magic == 0x20B:      # PE32+
        dd_off, os_ver_off, subsys_ver_off = opt + 112, opt + 40, opt + 48
    elif magic == 0x10B:    # PE32
        dd_off, os_ver_off, subsys_ver_off = opt + 96, opt + 40, opt + 48
    else:
        raise ValueError(f"未知 PE 类型 0x{magic:x}")
    import_rva = u32(buf, dd_off + 8)
    sec_off = opt + size_opt
    sections: list[tuple[int, int, int, int]] = []
    for i in range(num_sections):
        o = sec_off + i * 40
        va = u32(buf, o + 12)
        vsize = u32(buf, o + 8)
        raw_size = u32(buf, o + 16)
        raw_ptr = u32(buf, o + 20)
        sections.append((va, vsize, raw_ptr, raw_size))
    return dd_off, os_ver_off, subsys_ver_off, import_rva, sections


def patch(path: Path, check_only: bool, version_only: bool = False) -> bool:
    buf = bytearray(path.read_bytes())
    dd_off, os_ver_off, subsys_ver_off, import_rva, sections = parse_pe(buf)
    desc_off = rva_to_off(import_rva, sections)
    if desc_off is None:
        raise ValueError("导入表 RVA 无法映射到文件偏移")

    edits: list[tuple[int, bytes, bytes, str]] = []

    def cstr(off: int) -> bytes:
        end = buf.find(b"\0", off)
        if end < 0:
            raise ValueError(f"偏移 0x{off:x} 处没有 C 字符串结尾")
        return bytes(buf[off:end])

    if not version_only:
        for i in range(MAX_IMPORTS):
            d = desc_off + i * 20
            orig_thunk = u32(buf, d)
            name_rva = u32(buf, d + 12)
            first_thunk = u32(buf, d + 16)
            if orig_thunk == 0 and name_rva == 0 and first_thunk == 0:
                break
            dll_off = rva_to_off(name_rva, sections)
            if dll_off is None:
                continue
            dll_name = cstr(dll_off)
            low = dll_name.lower()
            # 每个导入描述符都要改：同一 DLL 可能有大小写不同的多个描述符，
            # 它们指向各自的 thunk 表，漏改任意一个都会留下 XP 缺失入口点。
            if low in REDIRECT and len(TARGET) <= len(dll_name):
                blob = TARGET + b"\0" * (len(dll_name) - len(TARGET))
                edits.append((dll_off, dll_name, blob, f"DLL {dll_name.decode()} -> bx.dll"))

    # 子系统版本 6.0 -> 5.1（仅当当前为 6.x 时）
    for off, label in ((os_ver_off, "MajorOperatingSystemVersion"),
                       (subsys_ver_off, "MajorSubsystemVersion")):
        cur_major = u16(buf, off)
        if cur_major >= 6:
            edits.append((off, struct.pack("<H", cur_major), struct.pack("<H", 5), f"{label} {cur_major}->5"))
            # 次版本降到 1
            edits.append((off + 2, struct.pack("<H", u16(buf, off + 2)), struct.pack("<H", 1), f"{label}.minor ->1"))

    if not edits:
        print(f"  [{path.name}] 无需改写（已是 bx.dll 或目标版本）")
        return False

    print(f"  [{path.name}] 计划改写 {len(edits)} 处:")
    for off, old, new, label in edits:
        print(f"    0x{off:08X}  {label}")
    if check_only:
        return True

    for off, old, new, label in edits:
        if len(buf[off : off + len(new)]) != len(new):
            raise ValueError(f"越界写入: 0x{off:x}")
        buf[off : off + len(new)] = new

    bak = path.with_suffix(path.suffix + ".xpbak")
    if not bak.exists():
        shutil.copy2(path, bak)
    # 避免原地写污染 cargo deps 中的硬链接产物
    import os
    tmp = path.with_suffix(path.suffix + ".patched")
    tmp.write_bytes(buf)
    os.replace(tmp, path)
    print(f"  [{path.name}] 已改写，备份: {bak.name}")
    return True


def main() -> int:
    args = sys.argv[1:]
    check_only = "--check" in args
    version_only = "--version-only" in args
    args = [a for a in args if a not in ("--check", "--version-only")]
    if not args:
        print(__doc__)
        return 2
    changed = 0
    for a in args:
        p = Path(a)
        print(f"检查: {p}")
        if patch(p, check_only, version_only):
            changed += 1
    print(f"完成：{changed} 个文件{'将被' if check_only else '已'}改写")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
