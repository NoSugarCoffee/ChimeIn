"""Normalize and check the single-extent HFS+ image produced by makehybrid.

DiscRecording sets Finder icon positions to (-1, -1), which leaves a nonempty
com.apple.FinderInfo attribute on every file and breaks strict code signing.
Only edit that default in the generated catalog, never the signed file data.
Record layouts: https://developer.apple.com/library/archive/technotes/tn/tn1150.html
"""

import mmap
import os
from pathlib import Path
import stat
import struct
import sys


def check(condition, message):
    if not condition:
        raise ValueError(message)


def normalize(image, stage):
    def number(offset, fmt="I"):
        return struct.unpack_from(">" + fmt, image, offset)[0]

    # Apple partition map, HFS+ volume header and its catalog file fork.
    check(image[1024:1026] == b"PM" and image[1072:1082] == b"Apple_HFS\0",
          "Expected makehybrid HFS partition")
    volume = number(1032) * 512
    header = volume + 1024
    check(image[header:header + 4] == b"H+\x00\x04", "Expected HFS+")
    block = number(header + 40)

    def extent(fork):
        length, _, blocks, start, count = struct.unpack_from(">QIIII", image, fork)
        offset = volume + start * block
        check(blocks == count and length <= count * block and
              offset + length <= len(image), "Expected a single contiguous extent")
        return offset, length

    catalog, length = extent(header + 272)
    size = number(catalog + 32, "H")
    leaf = number(catalog + 24)
    visited = set()
    paths = {2: stage}
    expected = set(stage.rglob("*"))
    while leaf:
        check(leaf not in visited and (leaf + 1) * size <= length, "Invalid catalog leaf")
        visited.add(leaf)
        node = catalog + leaf * size
        check(image[node + 8] == 255, "Expected a leaf node")
        for i in range(number(node + 10, "H")):
            key = node + number(node + size - 2 * (i + 1), "H")
            record = key + 2 + number(key, "H")
            kind = number(record, "H")
            parent = number(key + 2)
            if kind not in (1, 2) or parent == 1:  # Thread or volume root
                continue
            name = image[key + 8:record].decode("utf-16-be")
            path = paths[parent] / name
            expected.remove(path)
            if kind == 1:
                check(path.is_dir() and not path.is_symlink(), "Unexpected directory")
                paths[number(record + 8)] = path
            else:
                start, length_bytes = extent(record + 88)
                mode = number(record + 42, "H")
                if path.is_symlink():
                    check(stat.S_ISLNK(mode), "Expected symlink")
                    contents = os.fsencode(os.readlink(path))
                else:
                    check(stat.S_ISREG(mode) and (mode & 0o111) == (path.stat().st_mode & 0o111),
                          "Unexpected file mode")
                    contents = path.read_bytes()
                check(image[start:start + length_bytes] == contents, "File contents differ")

            info = record + 48
            if not path.is_symlink():
                metadata = image[info:info + 32]
                if metadata == bytes(10) + b"\xff" * 4 + bytes(18):
                    image[info + 10:info + 14] = bytes(4)
                else:
                    check(metadata == bytes(32), "Unexpected Finder metadata")
        leaf = number(node)
    check(not expected, "Missing staged files")


if __name__ == "__main__":
    with open(sys.argv[1], "r+b") as file, mmap.mmap(file.fileno(), 0) as image:
        normalize(image, Path(sys.argv[2]))
