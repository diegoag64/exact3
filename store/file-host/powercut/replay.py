"""Replay the kernel log-writes v1 framing at sector boundaries."""

from __future__ import annotations

import dataclasses
import os
import struct

MAGIC = 0x6A736677736872
SUPER = struct.Struct("<QQQI")
HEADER = struct.Struct("<QQQQ")
FLUSH = 1
FUA = 2
DISCARD = 4
MARK = 8
METADATA = 16


@dataclasses.dataclass
class Entry:
    index: int
    end: int
    offset: int
    length: int
    flags: int
    payload: bytes
    label: str | None

    @property
    def boundary(self):
        return bool(self.flags & (FLUSH | FUA))

    def apply(self, file):
        if self.flags & DISCARD:
            zero = bytes(min(self.length, 1024 * 1024))
            for done in range(0, self.length, len(zero)):
                data = zero[: self.length - done]
                if os.pwrite(file, data, self.offset + done) != len(data):
                    raise OSError("short replay write after discard")
        elif self.payload:
            if os.pwrite(file, self.payload, self.offset) != len(self.payload):
                raise OSError("short replay write")


def exact(file, length):
    data = file.read(length)
    if len(data) != length:
        raise ValueError("truncated dm-log-writes recording")
    return data


def entries(path, size):
    with path.open("rb") as log:
        magic, version, count, sector = SUPER.unpack(exact(log, SUPER.size))
        if (magic, version) != (MAGIC, 1) or sector not in (512, 4096) or not count:
            raise ValueError("unrecognized or empty dm-log-writes recording")
        log.seek(sector)
        for index in range(1, count + 1):
            block = exact(log, sector)
            start, length, flags, inline = HEADER.unpack_from(block)
            if flags & ~(FLUSH | FUA | DISCARD | MARK | METADATA):
                raise ValueError("unrecognized dm-log-writes flags")
            if (start + length) * sector > size:
                raise ValueError("dm-log-writes entry is past the replay disk")
            if flags & MARK:
                if flags != MARK or length or inline > sector - HEADER.size:
                    raise ValueError("malformed dm-log-writes mark")
                name = block[HEADER.size:HEADER.size + inline].decode("ascii")
                yield Entry(index, log.tell(), 0, 0, flags, b"", name)
                continue
            if inline:
                raise ValueError("unsupported inline dm-log-writes payload")
            if flags & DISCARD and (not length or flags & (FLUSH | FUA)):
                raise ValueError("malformed dm-log-writes discard")
            length *= sector
            payload = b"" if flags & DISCARD else exact(log, length)
            yield Entry(index, log.tell(), start * sector, length, flags, payload, None)


def prefix(log, entry, destination):
    with log.open("rb") as source, destination.open("wb") as short:
        header = bytearray(exact(source, SUPER.size))
        struct.pack_into("<Q", header, 16, entry.index)
        short.write(header)
        left = entry.end - SUPER.size
        while left:
            block = exact(source, min(left, 1024 * 1024))
            short.write(block)
            left -= len(block)
