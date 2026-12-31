#!/usr/bin/env python3
"""Patch a community iPhoneOS SDK so the open-source Swift 5.8.1 Linux toolchain
can import Apple's Dispatch/os Clang modules without Xcode.

The theos/sdks tarballs are generated for Objective-C / clang only: they lack the
`swift_name` attributes that Apple's Xcode SDK ships on the OS_dispatch_* classes
and protocols, and they miss a handful of typedef aliases that
`usr/lib/swift/Dispatch.swiftmodule/*.swiftinterface` references.

This script mutates only the local SDK copy (never the source tarball) and is
idempotent: it saves the first unpatched copy as `<file>.orig` and checks for
existing patch markers before applying each edit.
"""

import argparse
import pathlib
import re
import shutil
import sys

# Swift names that differ from mechanical CamelCase conversion.
CLASS_SPECIAL = {
    "dispatch_io": "DispatchIO",
    "dispatch_data": "__DispatchData",
    "dispatch_queue_attr": "__OS_dispatch_queue_attr",
    "dispatch_source": "DispatchSource",
    "dispatch_source_data_add": "DispatchSourceUserDataAdd",
    "dispatch_source_data_or": "DispatchSourceUserDataOr",
    "dispatch_source_data_replace": "DispatchSourceUserDataReplace",
    "dispatch_source_mach_recv": "DispatchSourceMachReceive",
    "dispatch_source_mach_send": "DispatchSourceMachSend",
    "dispatch_source_memorypressure": "DispatchSourceMemoryPressure",
    "dispatch_source_proc": "DispatchSourceProcess",
    "dispatch_source_vnode": "DispatchSourceFileSystemObject",
    "object": "OSObject",
}

PROTOCOL_SPECIAL = {
    **CLASS_SPECIAL,
    "dispatch_source": "DispatchSourceProtocol",
    "sec_trust": "__SecTrust",
}


def swift_name(n: str, special: dict) -> str:
    if n in special:
        return special[n]
    parts = n.split("_")
    prefix = parts[0]
    if prefix == "dispatch":
        return "Dispatch" + "".join(x[:1].upper() + x[1:] for x in parts[1:])
    if prefix == "os":
        return "OS" + "".join(x[:1].upper() + x[1:] for x in parts[1:])
    if prefix == "sec":
        return "Sec" + "".join(x[:1].upper() + x[1:] for x in parts[1:])
    if prefix == "axr":
        return "AXR" + "".join(x[:1].upper() + x[1:] for x in parts[1:])
    return "".join(x[:1].upper() + x[1:] for x in parts)


def load(path: pathlib.Path) -> str:
    if not path.exists():
        raise FileNotFoundError(path)
    orig = path.with_suffix(path.suffix + ".orig")
    if not orig.exists():
        shutil.copyfile(path, orig)
    return path.read_text()


def write(path: pathlib.Path, text: str) -> None:
    path.write_text(text)


def make_map_block(prefix: str, names: list, special: dict) -> str:
    lines = [
        "#ifndef " + prefix,
        "#define " + prefix + "(name) " + prefix + "_I(name)",
    ]
    for n in names:
        lines.append("#define " + prefix + "_" + n + ' "' + swift_name(n, special) + '"')
    lines += [
        "#define " + prefix + "_I(name) " + prefix + "_##name",
        "#endif",
    ]
    return "\n".join(lines)


def patch_object_header(sdk: pathlib.Path) -> None:
    path = sdk / "usr/include/os/object.h"
    base = load(path)
    if "OS_SWIFT_NAME_MAP_dispatch_queue" in base:
        return  # already patched

    names = set()
    for header in (sdk / "usr/include").rglob("*.h"):
        try:
            text = header.read_text(errors="ignore")
        except OSError:
            continue
        names.update(re.findall(r"\b[A-Z0-9_]*DECL[A-Z0-9_]*\(([a-zA-Z0-9_]+)", text))
    # DispatchSource sub-protocols used via OS_OBJECT_DECL_PROTOCOL indirectly.
    names.update({
        "dispatch_source", "dispatch_source_data_add", "dispatch_source_data_or",
        "dispatch_source_data_replace", "dispatch_source_mach_recv",
        "dispatch_source_mach_send", "dispatch_source_memorypressure",
        "dispatch_source_proc", "dispatch_source_read", "dispatch_source_signal",
        "dispatch_source_timer", "dispatch_source_vnode", "dispatch_source_write",
        "os_workgroup_intervalRepeatable", "os_workgroup_parallelRepeatable",
        "sec_certificate", "sec_identity", "sec_object",
        "sec_protocol_metadata", "sec_protocol_options", "sec_trust",
    })
    names = sorted(n for n in names if n not in ("name", "I") and re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", n))

    class_map = make_map_block("OS_SWIFT_NAME_MAP", names, CLASS_SPECIAL)
    protocol_map = make_map_block("OS_SWIFT_PROTOCOL_MAP", names, PROTOCOL_SPECIAL)

    marker_class = "#define OS_OBJECT_CLASS(name) OS_##name"
    assert marker_class in base
    base = base.replace(marker_class, marker_class + "\n\n" + protocol_map + "\n\n" + class_map, 1)

    bs, nl, tab = chr(92), chr(10), chr(9) * 2
    decl_base = (
        "#define OS_OBJECT_DECL_BASE(name, ...) " + bs + nl
        + tab + "@interface OS_OBJECT_CLASS(name) : __VA_ARGS__ " + bs + nl
    )
    assert decl_base in base, "OS_OBJECT_DECL_BASE anchor missing"
    base = base.replace(
        decl_base,
        decl_base.replace(
            tab + "@interface OS_OBJECT_CLASS(name) : __VA_ARGS__ " + bs + nl,
            tab + "__attribute__((swift_name(OS_SWIFT_NAME_MAP(name)))) " + bs + nl
            + tab + "@interface OS_OBJECT_CLASS(name) : __VA_ARGS__ " + bs + nl,
        ),
        1,
    )

    decl_proto = (
        "#define OS_OBJECT_DECL_PROTOCOL(name, ...) " + bs + nl
        + tab + "@protocol OS_OBJECT_CLASS(name) __VA_ARGS__ " + bs + nl
    )
    assert decl_proto in base, "OS_OBJECT_DECL_PROTOCOL anchor missing"
    base = base.replace(
        decl_proto,
        decl_proto.replace(
            tab + "@protocol OS_OBJECT_CLASS(name) __VA_ARGS__ " + bs + nl,
            tab + "__attribute__((swift_name(OS_SWIFT_PROTOCOL_MAP(name)))) " + bs + nl
            + tab + "@protocol OS_OBJECT_CLASS(name) __VA_ARGS__ " + bs + nl,
        ),
        1,
    )

    base = base.replace(
        '- (instancetype)init OS_SWIFT_UNAVAILABLE("Unavailable in Swift")',
        "- (instancetype)init",
    )
    write(path, base)


def patch_after_enum(sdk: pathlib.Path, rel: str, macro: str, alias: str, swift: str) -> None:
    path = sdk / rel
    base = load(path)
    m = re.search(re.escape(macro) + r"[^;]*\);", base, re.S)
    assert m, f"{macro} not found in {rel}"
    if swift not in base:
        insert = f'\n__attribute__((swift_name("{swift}"))) typedef {alias} {swift};'
        base = base[:m.end()] + insert + base[m.end():]
    write(path, base)


def patch_source_type(sdk: pathlib.Path) -> None:
    path = sdk / "usr/include/dispatch/source.h"
    base = load(path)
    old = "typedef const struct dispatch_source_type_s *dispatch_source_type_t;"
    if "__dispatch_source_type_t" not in base:
        assert old in base
        base = base.replace(
            old,
            'typedef const struct dispatch_source_type_s *dispatch_source_type_t '
            '__attribute__((swift_name("__dispatch_source_type_t")));',
            1,
        )
        write(path, base)


def patch_dispatch_group(sdk: pathlib.Path) -> None:
    path = sdk / "usr/include/dispatch/group.h"
    base = load(path)
    bridge = """
#if defined(__OBJC__) && defined(__swift__) && OS_OBJECT_USE_OBJC
@interface OS_dispatch_group (HiwaraSwiftBridge)
- (void)enter;
- (void)leave;
@end
#endif
"""
    if "HiwaraSwiftBridge" not in base:
        base += bridge
    write(path, base)


def copy_clang_includes(sdk: pathlib.Path, clang_include: pathlib.Path) -> None:
    if not clang_include.is_dir():
        raise FileNotFoundError(f"clang builtin headers not found: {clang_include}")
    dest = sdk / "usr/include"
    for header in clang_include.glob("*.h"):
        target = dest / header.name
        if not target.exists():
            shutil.copyfile(header, target)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("sdk", type=pathlib.Path)
    ap.add_argument("--clang-include", type=pathlib.Path)
    args = ap.parse_args()
    sdk = args.sdk
    if not (sdk / "usr/include/os/object.h").exists():
        print(f"not an iPhoneOS SDK: {sdk}", file=sys.stderr)
        return 1
    patch_object_header(sdk)
    patch_after_enum(sdk, "usr/include/dispatch/queue.h",
                     "DISPATCH_ENUM(dispatch_autorelease_frequency",
                     "dispatch_autorelease_frequency_t", "__dispatch_autorelease_frequency_t")
    patch_after_enum(sdk, "usr/include/os/log.h",
                     "OS_ENUM(os_log_type", "os_log_type_t", "OSLogType")
    patch_after_enum(sdk, "usr/include/os/signpost.h",
                     "OS_ENUM(os_signpost_type", "os_signpost_type_t", "OSSignpostType")
    patch_source_type(sdk)
    patch_dispatch_group(sdk)
    if args.clang_include:
        copy_clang_includes(sdk, args.clang_include)
    print("SDK patched:", sdk)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
