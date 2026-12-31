#!/usr/bin/env python3
"""Generate the iOS AppIcon set from the original vector artwork.

Source of truth: ``edit/logo-_2.0.svg`` (the full-size 2.0 artwork whose
diamond spans ~71% of the canvas).  Rather than cropping or resampling an
existing raster icon, we widen the SVG ``viewBox`` by ``1 / SCALE`` and extend
the square background + clipping rect to the new bounds.  All artwork paths,
gradients and drop shadows are untouched, so the logo is rendered at native
vector quality with a balanced margin.  iOS applies the rounded mask itself,
so every generated PNG is opaque RGB.

Rasterisation uses an installed Chrome/Edge headless browser (no extra Python
packages); sizing uses only the standard library.

Usage: python3 scripts/ios/gen-icons.py [scale]
"""
from __future__ import annotations

import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCE_SVG = ROOT / "edit" / "logo-_2.0.svg"
ICON_DIR = ROOT / "src-tauri" / "icons" / "ios"

# 1.0 = original artwork (~71% diamond width, too tight for iOS);
# 0.80 = ~57% diamond width with comfortable margins on all sides.
DEFAULT_SCALE = 0.80
CANVAS = 1024

# filename -> pixel size (matching Tauri's iOS icon set)
SIZES = {
    "AppIcon-20x20@1x.png": 20,
    "AppIcon-20x20@2x.png": 40,
    "AppIcon-20x20@2x-1.png": 40,
    "AppIcon-20x20@3x.png": 60,
    "AppIcon-29x29@1x.png": 29,
    "AppIcon-29x29@2x.png": 58,
    "AppIcon-29x29@2x-1.png": 58,
    "AppIcon-29x29@3x.png": 87,
    "AppIcon-40x40@1x.png": 40,
    "AppIcon-40x40@2x.png": 80,
    "AppIcon-40x40@2x-1.png": 80,
    "AppIcon-40x40@3x.png": 120,
    "AppIcon-60x60@2x.png": 120,
    "AppIcon-60x60@3x.png": 180,
    "AppIcon-76x76@1x.png": 76,
    "AppIcon-76x76@2x.png": 152,
    "AppIcon-83.5x83.5@2x.png": 167,
    "AppIcon-512@2x.png": 1024,
}


def build_svg(scale: float) -> str:
    """Widen viewBox and background/clip rects; leave all artwork paths intact."""
    source = SOURCE_SVG.read_text(encoding="utf-8")
    orig = 1451.34
    span = orig / scale
    pad = (span - orig) / 2.0
    svg = source.replace(
        'viewBox="0 0 1451.34 1451.34"',
        f'viewBox="{-pad:.2f} {-pad:.2f} {span:.2f} {span:.2f}"',
    )
    svg, n1 = re.subn(
        r'<rect class="cls-4"[^>]*/>',
        f'<rect class="cls-4" x="{-pad:.2f}" y="{-pad:.2f}" '
        f'width="{span:.2f}" height="{span:.2f}"/>',
        svg,
    )
    svg, n2 = re.subn(
        r'<rect class="cls-2" width="1451.34" height="1451.34" rx="226.77" ry="226.77"/>',
        f'<rect class="cls-2" x="{-pad:.2f}" y="{-pad:.2f}" '
        f'width="{span:.2f}" height="{span:.2f}"/>',
        svg,
    )
    if 'viewBox="-' not in svg or n1 != 1 or n2 != 1:
        raise RuntimeError("unexpected SVG structure in " + str(SOURCE_SVG))
    return svg


def find_browser() -> Path:
    candidates = [
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ]
    for exe in candidates:
        if Path(exe).is_file():
            return Path(exe)
    for name in ("chrome", "google-chrome", "chromium", "msedge"):
        found = shutil.which(name)
        if found:
            return Path(found)
    raise RuntimeError("未找到 Chrome / Edge，无法渲染 SVG 原稿")


def render_svg(svg: str, browser: Path, work: Path) -> Path:
    svg_path = work / "appicon.svg"
    png_path = work / "appicon-1024.png"
    svg_path.write_text(svg, encoding="utf-8")
    cmd = [
        str(browser),
        "--headless=new",
        "--disable-gpu",
        "--hide-scrollbars",
        "--force-device-scale-factor=1",
        f"--window-size={CANVAS},{CANVAS}",
        "--virtual-time-budget=2000",
        f"--screenshot={png_path}",
        svg_path.as_uri(),
    ]
    subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    if not png_path.is_file():
        raise RuntimeError("浏览器未生成图标 PNG")
    return png_path


def read_png(path: Path) -> tuple[int, int, int, bytearray]:
    """Decode an 8-bit RGB/RGBA PNG into (width, height, bpp, pixels)."""
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"not a PNG: {path}")
    pos = 8
    width = height = color_type = bit_depth = 0
    idat = bytearray()
    while pos < len(data):
        length = struct.unpack_from(">I", data, pos)[0]
        kind = data[pos + 4 : pos + 8]
        chunk = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if kind == b"IHDR":
            width, height, bit_depth, color_type = struct.unpack_from(">IIBB", chunk, 0)
        elif kind == b"IDAT":
            idat.extend(chunk)
        elif kind == b"IEND":
            break
    if bit_depth != 8 or color_type not in (2, 6):
        raise ValueError(f"unsupported PNG format ({bit_depth}bit, type {color_type}): {path}")
    bpp = 4 if color_type == 6 else 3
    raw = zlib.decompress(bytes(idat))
    stride = width * bpp
    out = bytearray(stride * height)
    prev = bytearray(stride)
    src = 0
    dst = 0
    for _ in range(height):
        filt = raw[src]
        src += 1
        line = bytearray(raw[src : src + stride])
        src += stride
        if filt == 1:  # Sub
            for i in range(bpp, stride):
                line[i] = (line[i] + line[i - bpp]) & 0xFF
        elif filt == 2:  # Up
            for i in range(stride):
                line[i] = (line[i] + prev[i]) & 0xFF
        elif filt == 3:  # Average
            for i in range(stride):
                left = line[i - bpp] if i >= bpp else 0
                line[i] = (line[i] + ((left + prev[i]) >> 1)) & 0xFF
        elif filt == 4:  # Paeth
            for i in range(stride):
                a = line[i - bpp] if i >= bpp else 0
                b = prev[i]
                c = prev[i - bpp] if i >= bpp else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                line[i] = (line[i] + pr) & 0xFF
        elif filt != 0:
            raise ValueError(f"unknown PNG filter {filt}")
        out[dst : dst + stride] = line
        prev = line
        dst += stride
    return width, height, bpp, out


def downsample_rgb(src: bytearray, sw: int, sh: int, dw: int, dh: int) -> bytearray:
    """Area-average downsample an opaque RGB image."""
    out = bytearray(dw * dh * 3)
    xs = [sw * x // dw for x in range(dw + 1)]
    ys = [sh * y // dh for y in range(dh + 1)]
    for dy in range(dh):
        y0, y1 = ys[dy], max(ys[dy] + 1, ys[dy + 1])
        for dx in range(dw):
            x0, x1 = xs[dx], max(xs[dx] + 1, xs[dx + 1])
            acc_r = acc_g = acc_b = 0
            for y in range(y0, y1):
                row = y * sw * 3
                for x in range(x0, x1):
                    p = row + x * 3
                    acc_r += src[p]
                    acc_g += src[p + 1]
                    acc_b += src[p + 2]
            n = (x1 - x0) * (y1 - y0)
            q = (dy * dw + dx) * 3
            out[q] = acc_r // n
            out[q + 1] = acc_g // n
            out[q + 2] = acc_b // n
    return out


def write_rgb_png(path: Path, size: int, rgb: bytearray) -> None:
    """Write an opaque 8-bit RGB PNG (filter 0)."""
    stride = size * 3
    raw = bytearray((stride + 1) * size)
    for y in range(size):
        raw[y * (stride + 1)] = 0
        raw[y * (stride + 1) + 1 : (y + 1) * (stride + 1)] = rgb[y * stride : (y + 1) * stride]

    def chunk(kind: bytes, payload: bytes) -> bytes:
        crc = zlib.crc32(kind + payload) & 0xFFFFFFFF
        return struct.pack(">I", len(payload)) + kind + payload + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)
    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + chunk(b"IEND", b"")
    )
    path.write_bytes(png)


def main() -> None:
    scale = float(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_SCALE
    if not 0.3 <= scale <= 1.0:
        raise ValueError("scale must be between 0.3 and 1.0")
    browser = find_browser()
    svg = build_svg(scale)
    with tempfile.TemporaryDirectory(prefix="hiwara-icon-") as td:
        rendered = render_svg(svg, browser, Path(td))
        w, h, bpp, pixels = read_png(rendered)
        if (w, h) != (CANVAS, CANVAS):
            raise RuntimeError(f"unexpected render size {w}x{h}")
        if bpp == 4:
            rgb = bytearray(CANVAS * CANVAS * 3)
            for i in range(CANVAS * CANVAS):
                p, q = i * 4, i * 3
                a = pixels[p + 3]
                if a == 255:
                    rgb[q : q + 3] = pixels[p : p + 3]
                else:
                    # Composite onto background color so iOS icons stay opaque.
                    rgb[q] = (pixels[p] * a + 38 * (255 - a) + 127) // 255
                    rgb[q + 1] = (pixels[p + 1] * a + 143 * (255 - a) + 127) // 255
                    rgb[q + 2] = (pixels[p + 2] * a + 132 * (255 - a) + 127) // 255
        else:
            rgb = pixels

        ICON_DIR.mkdir(parents=True, exist_ok=True)
        for name, size in sorted(SIZES.items(), key=lambda kv: kv[1]):
            if size == CANVAS:
                data = rgb
            elif size >= 128:
                mid = 256
                mid_rgb = downsample_rgb(rgb, CANVAS, CANVAS, mid, mid)
                data = downsample_rgb(mid_rgb, mid, mid, size, size)
            else:
                data = downsample_rgb(rgb, CANVAS, CANVAS, size, size)
            dst = ICON_DIR / name
            write_rgb_png(dst, size, data)
            print(f"[icons] {name} ({size}x{size}, {dst.stat().st_size} B)")
    print(f"[icons] source: {SOURCE_SVG.name}, scale={scale}, renderer={browser.name}")


if __name__ == "__main__":
    main()
