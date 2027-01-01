#!/usr/bin/env python3
"""Print only differing WebAssembly section identities, sizes and SHA-256."""
import hashlib
from pathlib import Path
import sys

def sections(path):
    data = path.read_bytes()
    assert data.startswith(b"\x00asm\x01\x00\x00\x00")
    offset = 8
    result = []
    while offset < len(data):
        section = data[offset]
        offset += 1
        size = shift = 0
        while True:
            byte = data[offset]
            offset += 1
            size |= (byte & 127) << shift
            if byte < 128:
                break
            shift += 7
            if shift > 35:
                raise ValueError("invalid section length")
        payload = data[offset:offset + size]
        assert len(payload) == size
        result.append((section, size, hashlib.sha256(payload).hexdigest()))
        offset += size
    return result

left, right = map(sections, map(Path, sys.argv[1:3]))
for index in range(max(len(left), len(right))):
    a = left[index] if index < len(left) else None
    b = right[index] if index < len(right) else None
    if a != b:
        print(f"section {index}: round a {a}, round b {b}")
