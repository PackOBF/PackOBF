"""Valid synthetic Ogg Vorbis templates and pure-Python serial patching."""
from __future__ import annotations

import base64
import struct
import zlib
from functools import lru_cache

# Zlib-compressed synthetic sine-wave Ogg Vorbis payloads:
# - mono_short: 22050 Hz, mono, 0.12s (440 Hz)
# - stereo_short: 22050 Hz, stereo, 0.15s (523.25 Hz)
# - mono_medium: 22050 Hz, mono, 2.2s (330 Hz; exercises >2s dynamic quality)
_COMPRESSED_TEMPLATES: dict[str, str] = {
    'mono_short': (
        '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'
    ),
    'stereo_short': (
        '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'
        'Phsv/tVkf/TdVyfynmrfHRz6H246rnc='
    ),
    'mono_medium': (
        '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'
    ),
}


def _build_ogg_crc_table() -> tuple[int, ...]:
    table = []
    for i in range(256):
        r = i << 24
        for _ in range(8):
            if r & 0x80000000:
                r = ((r << 1) ^ 0x04C11DB7) & 0xFFFFFFFF
            else:
                r = (r << 1) & 0xFFFFFFFF
        table.append(r)
    return tuple(table)


_OGG_CRC_TABLE = _build_ogg_crc_table()


def _ogg_crc(data: bytes | bytearray) -> int:
    crc = 0
    table = _OGG_CRC_TABLE
    for b in data:
        crc = ((crc << 8) & 0xFFFFFFFF) ^ table[((crc >> 24) ^ b) & 0xFF]
    return crc


@lru_cache(maxsize=8)
def _raw_template(kind: str) -> bytes:
    return zlib.decompress(base64.b64decode(_COMPRESSED_TEMPLATES[kind]))


def make_ogg(kind: str = "mono_short", serial: int = 1) -> bytes:
    """Return a valid Ogg Vorbis stream with the requested bitstream serial."""
    data = _raw_template(kind)
    if serial == 1:
        return data
    out = bytearray()
    pos = 0
    new_serial = serial & 0xFFFFFFFF
    while pos < len(data):
        if data[pos : pos + 4] != b"OggS":
            raise ValueError(f"Invalid OggS magic at offset {pos}")
        nseg = data[pos + 26]
        body_len = sum(data[pos + 27 : pos + 27 + nseg])
        page_len = 27 + nseg + body_len
        page = bytearray(data[pos : pos + page_len])
        struct.pack_into("<I", page, 14, new_serial)
        page[22:26] = b"\x00\x00\x00\x00"
        struct.pack_into("<I", page, 22, _ogg_crc(page))
        out.extend(page)
        pos += page_len
    return bytes(out)
