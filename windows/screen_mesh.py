#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Prepare a stock-looking, higher-capacity screen for Game-DeVIce.

Usage: python -I windows/screen_mesh.py original.zdr output.zdr
The input must be the unmodified, loose le_screen_b_smartphone_01a.zdr on
1.0.2.1. The play variant has different bindings and is deliberately rejected.
No game archive, VISE installation or third-party Python module is required.
"""

import argparse
import hashlib
import math
from pathlib import Path
import struct


SOURCE_SHA256 = "8f53158f839907f54e5da4aa7113352ab84feaad7f07ef40361fdff4fc19a017"
VERTICES = 1024
GROUPS = 10
PER_GROUP = 120
TOTAL = GROUPS * PER_GROUP
HEAD = 12 + GROUPS * 16
INDEX_BYTES = HEAD + 6 * TOTAL   # body::meshlets excludes buffer padding
SYSTEM, GRAPHICS = 0x50000000, 0x60000000

# Offsets in the verified standard drawable's system section. Its one model
# box ends immediately before DESC. Writing a second box would corrupt it.
FORMAT, IB, GEOMETRY, VB, DESC = 0x4E0, 0x690, 0x880, 0x8D0, 0xA50
# System vertex-format slot, GPU attribute, bytes per vertex in stream order.
STREAMS = ((0, 0, 8), (4, 2, 4), (24, 1, 4), (25, 12, 4), (28, 3, 4), (29, 4, 4))


def check(ok, message):
    if not ok:
        raise ValueError(message)


def u32(data, at):
    return struct.unpack_from("<I", data, at)[0]


def u64(data, at):
    return struct.unpack_from("<Q", data, at)[0]


def sections(data):
    magic, version, sf, gf = struct.unpack_from("<4I", data)
    check((magic, version, sf & 15, gf & 15) == (0x38435352, 0x1FB1, 11, 1),
          "unexpected RSC8 header")
    split = 16 + (sf & 0x7FFFFFF0)
    check(split + (gf & 0xFFFFFFF0) == len(data), "incorrect section sizes")
    sys, gfx = data[16:split], data[split:]
    check(u64(sys, GEOMETRY + 8) == SYSTEM + VB and
          u64(sys, VB + 64) == SYSTEM + FORMAT and
          u64(sys, GEOMETRY + 64) == SYSTEM + DESC and
          u64(sys, DESC) == SYSTEM + IB, "unexpected screen layout")

    def buffer(at):
        start = u64(sys, at + 24) - GRAPHICS
        end = start + 4 * u32(sys, at + 8)
        check(u32(sys, at + 12) & 0xFFFF == 4 and 0 <= start < end <= len(gfx),
              "invalid graphics buffer")
        return gfx[start:end]

    return sys, buffer(VB), buffer(IB)


def geometry_id(vertices, indices):
    # Same content id convention as VISE stream-prop/drawable_write.py.
    value = 0xCBF29CE484222325
    for byte in vertices + indices:
        value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return value & ~0xFF


def expand_vertices(sys, src):
    # Copy each stream separately. In particular, do not convert the screen
    # to the mode-0 axis order used by VISE's general-purpose OBJ writer.
    dst = bytearray(src[:128])
    for slot, attr, width in STREAMS:
        old = u32(sys, FORMAT + slot * 4)
        desc = u32(src, attr * 4)
        check(desc >> 7 == old, "inconsistent stock stream offset")
        struct.pack_into("<I", sys, FORMAT + slot * 4, len(dst))
        struct.pack_into("<I", dst, attr * 4, len(dst) << 7 | (desc & 127))
        dst += src[old:old + 4 * width]
        dst += src[old:old + width] * (VERTICES - 4)
    flags = u32(sys, FORMAT + 0x138)
    struct.pack_into("<I", sys, FORMAT + 0x138, VERTICES << 10 | (flags & 1023))
    return dst


def sphere(vb, ib):
    # VISE's cluster centres use three biased 12-bit coordinates on a
    # 1/16 m grid. Keep the donor cell. Bound all four corners with half
    # a cell diagonal to spare, rounding the radius up to binary16.
    xy, z = struct.unpack_from("<II", ib, 20)
    centre = [((c & 4095) - 2048 + 0.5) / 16 for c in (xy, xy >> 12, z)]
    lo = struct.unpack_from("<3f", vb, 96)
    step = struct.unpack_from("<3f", vb, 112)
    check(u32(vb, 108) == 2, "expected direct XYZ quantization")
    farthest = 0.0
    for i in range(4):
        a, b = struct.unpack_from("<II", vb, 128 + 8 * i)
        packed = (a >> 8, (b & 65535) << 8 | (a & 255), b >> 16)
        point = [l + q * s for l, q, s in zip(lo, packed, step)]
        farthest = max(farthest, math.dist(centre, point))
    radius = max(struct.unpack_from("<e", ib, 14)[0], farthest + math.sqrt(3) / 32)
    bits = struct.unpack("<H", struct.pack("<e", radius))[0]
    if struct.unpack("<e", struct.pack("<H", bits))[0] < radius:
        bits += 1
    # Unset directional cone bits, as in the stock handset shell and the
    # VISE writer. A future curved surface need not face the quad's normal.
    return bits, xy & 0xFFFFFF, z & 4095


def expand_indices(vb, src):
    check(struct.unpack_from("<3I", src) == (0x80000001, 2, 4),
          "expected a single stock quad")
    radius, xy, z = sphere(vb, src)
    counts = (radius << 16) | ((PER_GROUP - 1) << 7) | (PER_GROUP - 1)
    dst = bytearray((INDEX_BYTES + 15) & ~15)
    struct.pack_into("<3I", dst, 0, 0x80000000 | GROUPS, TOTAL, TOTAL)
    for group in range(GROUPS):
        first = group * PER_GROUP
        struct.pack_into("<4I", dst, 12 + 16 * group, counts,
                         first | first << 16, xy, z)
        for t in range(first, first + PER_GROUP):
            struct.pack_into("<I", dst, HEAD + 4 * t, group << 21)
    # Keep the two original triangles and their four vertex references.
    # Every other triangle uses local [0,0,0], with its own meshlet id.
    dst[HEAD:HEAD + 8] = src[28:36]
    refs = HEAD + 4 * TOTAL
    dst[refs:refs + 8] = src[36:44]
    return dst


def validate(source, result):
    """Reparse the loose file and check both the idle image and editable room."""
    orig, stock_vb, stock_ib = sections(source)
    sys, vb, ib = sections(result)
    check(len(sys) == len(orig) and result[:12] == source[:12], "system size changed")
    check(len(vb) == 128 + 28 * VERTICES and len(ib) == (INDEX_BYTES + 15) & ~15,
          "unexpected buffer lengths")
    ib_offset = (len(vb) + 255) & ~255
    check(u64(sys, VB + 24) == GRAPHICS and u64(sys, IB + 24) == GRAPHICS + ib_offset,
          "unexpected graphics addresses")
    start = 16 + len(sys)
    check(len(result) == start + ib_offset + len(ib) and
          not any(result[start + len(vb):start + ib_offset]), "invalid graphics padding")
    check(u64(sys, GEOMETRY + 48) == geometry_id(vb, ib), "geometry id mismatch")
    check(u64(sys, DESC + 8) == GROUPS | TOTAL << 16 | TOTAL << 40,
          "invalid geometry counts")
    check(u32(sys, FORMAT + 0x138) == VERTICES << 10 | (u32(orig, FORMAT + 0x138) & 1023),
          "invalid vertex count")

    # No material, shape, bounds, pointer or shader changes outside the
    # explicit size, placement and identity fields below.
    restored = bytearray(sys)
    for start, length in ((FORMAT + 0x138, 4), (VB + 8, 4), (IB + 8, 4),
                          (IB + 24, 8), (DESC + 8, 8), (GEOMETRY + 48, 8)):
        restored[start:start + length] = orig[start:start + length]
    header = bytearray(vb[:128])
    at = 128
    for slot, attr, width in STREAMS:
        fmt = FORMAT + slot * 4
        old = u32(orig, fmt)
        check(u32(sys, fmt) == at and u32(vb, attr * 4) >> 7 == at,
              "invalid expanded stream offsets")
        check((u32(vb, attr * 4) ^ u32(stock_vb, attr * 4)) & 127 == 0,
              "attribute type changed")
        restored[fmt:fmt + 4] = orig[fmt:fmt + 4]
        header[attr * 4:attr * 4 + 4] = stock_vb[attr * 4:attr * 4 + 4]
        for i in range(VERTICES):
            src = old + (i if i < 4 else 0) * width
            check(vb[at:at + width] == stock_vb[src:src + width], "vertex data changed")
            at += width
    check(at == len(vb) and header == stock_vb[:128] and restored == orig,
          "unexpected donor changes")

    check(struct.unpack_from("<3I", ib) == (0x80000000 | GROUPS, TOTAL, TOTAL),
          "invalid meshlet header")
    bounds = sphere(stock_vb, stock_ib)
    for i in range(GROUPS):
        counts, first, xy, z = struct.unpack_from("<4I", ib, 12 + 16 * i)
        check((counts >> 16, xy, z) == bounds, "invalid culling data")
        check((counts & 0xFFFF) == (PER_GROUP - 1) * 129 and
              (first & 65535) == first >> 16 == i * PER_GROUP, "invalid meshlet range")
    for i in range(TOTAL):
        word = u32(ib, HEAD + i * 4)
        expected = u32(stock_ib, 28 + 4 * i) if i < 2 else 0
        check(word >> 21 == i // PER_GROUP and (word & 0x1FFFFF) == expected,
              "invalid resting triangle")
    refs = HEAD + 4 * TOTAL
    check(ib[refs:refs + 8] == stock_ib[36:44] and not any(ib[refs + 8:]),
          "unexpected vertex references or padding")


def build(source):
    if hashlib.sha256(source).hexdigest() != SOURCE_SHA256:
        raise ValueError("expected the original standard 1.0.2.1 phone screen")
    original, old_vb, old_ib = sections(source)
    sys = bytearray(original)
    vb = expand_vertices(sys, old_vb)
    ib = expand_indices(old_vb, old_ib)
    gfx = vb + bytes(-len(vb) % 256) + ib
    struct.pack_into("<I", sys, VB + 8, len(vb) // 4)
    struct.pack_into("<I", sys, IB + 8, len(ib) // 4)
    struct.pack_into("<Q", sys, IB + 24, GRAPHICS + len(gfx) - len(ib))
    struct.pack_into("<Q", sys, DESC + 8, GROUPS | TOTAL << 16 | TOTAL << 40)
    struct.pack_into("<Q", sys, GEOMETRY + 48, geometry_id(vb, ib))
    result = source[:12] + struct.pack("<I", len(gfx) | (u32(source, 12) & 15)) + sys + gfx
    validate(source, result)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="original uncompressed RSC8 display file")
    parser.add_argument("output", type=Path, help="new file for the stream override")
    args = parser.parse_args()
    try:
        source = args.source.read_bytes()
        result = build(source)
        args.output.parent.mkdir(parents=True, exist_ok=True)
        if args.output.exists():
            check(args.output.read_bytes() == result, "refusing to overwrite a different file")
        else:
            with args.output.open("xb") as output:
                output.write(result)
        validate(source, args.output.read_bytes())
    except (OSError, ValueError, struct.error) as exc:
        parser.error(str(exc))
    print(f"{args.output} ({len(result)} bytes)")
    print(f"SHA-256 {hashlib.sha256(result).hexdigest()}")


if __name__ == "__main__":
    main()
