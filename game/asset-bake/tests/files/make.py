"""Writes the PNG fixtures `tests/png.rs` decodes, compressed by Python's zlib at
level 9, from the samples that test makes: `python3 make.py` in this directory."""

import struct
import zlib

W, H = 13, 11


def sample(x, y, c, depth):
    v = ((x * 7919) ^ (y * 104729) ^ (c * 1000003)) & 0xFFFFFFFF
    return v % (1 << depth)


def paeth(a, b, c):
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    return a if pa <= pb and pa <= pc else (b if pb <= pc else c)


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def write(name, colour, depth, channels, palette=b""):
    bits = channels * depth
    stride = (W * bits + 7) // 8
    bpp = (bits + 7) // 8
    raw, prior = b"", bytes(stride)
    for y in range(H):
        line = bytearray(stride)
        for i in range(W * channels):
            v = sample(i // channels, y, i % channels, depth)
            if depth == 16:
                line[2 * i : 2 * i + 2] = struct.pack(">H", v)
            elif depth == 8:
                line[i] = v
            else:
                bit = i * depth
                line[bit // 8] |= v << (8 - depth - bit % 8)
        f = y % 5
        out = bytearray([f])
        for i in range(stride):
            a = line[i - bpp] if i >= bpp else 0
            b = prior[i]
            c = prior[i - bpp] if i >= bpp else 0
            pred = [0, a, b, (a + b) // 2, paeth(a, b, c)][f]
            out.append((line[i] - pred) & 0xFF)
        raw += bytes(out)
        prior = bytes(line)
    head = struct.pack(">IIBBBBB", W, H, depth, colour, 0, 0, 0)
    body = chunk(b"IHDR", head) + (chunk(b"PLTE", palette) if palette else b"")
    body += chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")
    with open(name + ".png", "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + body)


write("rgba8", 6, 8, 4)
write("grey16", 0, 16, 1)
write("greyalpha8", 4, 8, 2)
write("palette4", 3, 4, 1, bytes(b for i in range(16) for b in (i, i * 3 % 256, 255 - i)))
