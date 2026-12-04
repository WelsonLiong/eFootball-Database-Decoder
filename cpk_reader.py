"""Self-contained CriWare CPK reader for eFootball database archives.

Supports encrypted @UTF tables (0x5F / * 0x15 XOR) and CRILAYLA decompression
purely in Python so users do not need any external extraction tool.
"""

from __future__ import annotations

from pathlib import Path
import struct
from typing import Iterator

UTF_MAGIC = b"@UTF"
CRILAYLA_MAGIC = b"CRILAYLA"


def _decrypt_utf(buf: bytes) -> bytes:
    if buf[:4] == UTF_MAGIC:
        return buf
    out = bytearray(buf)
    m = 0x5F
    for i in range(len(out)):
        out[i] ^= m
        m = (m * 0x15) & 0xFF
    if bytes(out[:4]) != UTF_MAGIC:
        raise ValueError("Invalid or unsupported @UTF table in CPK")
    return bytes(out)


def _read_cstr(buf: bytes, offset: int) -> str:
    end = buf.find(b"\x00", offset)
    if end == -1:
        end = len(buf)
    return buf[offset:end].decode("utf-8", errors="replace")


def _parse_utf(buf: bytes) -> list[dict]:
    """Parse a CriWare @UTF table into a list of row dicts."""
    buf = _decrypt_utf(buf)
    table_size = struct.unpack_from(">I", buf, 4)[0]
    rows_offset = struct.unpack_from(">I", buf, 8)[0] + 8
    strings_offset = struct.unpack_from(">I", buf, 12)[0] + 8
    data_offset = struct.unpack_from(">I", buf, 16)[0] + 8
    col_count = struct.unpack_from(">H", buf, 24)[0]
    row_width = struct.unpack_from(">H", buf, 26)[0]
    row_count = struct.unpack_from(">I", buf, 28)[0]

    # Column definitions start at offset 32.
    pos = 32
    cols: list[tuple[str, int, int, object]] = []
    for _ in range(col_count):
        flags = buf[pos]
        pos += 1
        name_off = struct.unpack_from(">I", buf, pos)[0]
        pos += 4
        name = _read_cstr(buf, strings_offset + name_off)
        storage = flags & 0xF0
        ctype = flags & 0x0F
        const_val = None
        if storage == 0x30:
            const_val, pos = _read_value(buf, pos, ctype, strings_offset, data_offset)
        cols.append((name, storage, ctype, const_val))

    rows: list[dict] = []
    for r in range(row_count):
        rpos = rows_offset + r * row_width
        row: dict = {}
        for name, storage, ctype, const_val in cols:
            if storage == 0x50:
                val, rpos = _read_value(buf, rpos, ctype, strings_offset, data_offset)
                row[name] = val
            elif storage == 0x30:
                row[name] = const_val
            else:
                row[name] = None
        rows.append(row)

    _ = table_size
    return rows


def _read_value(
    buf: bytes, pos: int, ctype: int, strings_offset: int, data_offset: int
) -> tuple[object, int]:
    if ctype == 0:
        return buf[pos], pos + 1
    if ctype == 1:
        return struct.unpack_from(">b", buf, pos)[0], pos + 1
    if ctype == 2:
        return struct.unpack_from(">H", buf, pos)[0], pos + 2
    if ctype == 3:
        return struct.unpack_from(">h", buf, pos)[0], pos + 2
    if ctype == 4:
        return struct.unpack_from(">I", buf, pos)[0], pos + 4
    if ctype == 5:
        return struct.unpack_from(">i", buf, pos)[0], pos + 4
    if ctype == 6:
        return struct.unpack_from(">Q", buf, pos)[0], pos + 8
    if ctype == 7:
        return struct.unpack_from(">q", buf, pos)[0], pos + 8
    if ctype == 8:
        return struct.unpack_from(">f", buf, pos)[0], pos + 4
    if ctype == 10:
        off = struct.unpack_from(">I", buf, pos)[0]
        return _read_cstr(buf, strings_offset + off), pos + 4
    if ctype == 11:
        off, sz = struct.unpack_from(">II", buf, pos)
        return buf[data_offset + off : data_offset + off + sz], pos + 8
    raise ValueError(f"Unsupported @UTF column type: {ctype}")


def _decompress_crilayla(buf: bytes) -> bytes:
    if buf[:8] != CRILAYLA_MAGIC:
        return buf
    uncomp_size, header_offset = struct.unpack_from("<II", buf, 8)
    result = bytearray(uncomp_size + 0x100)
    result[:0x100] = buf[0x10 + header_offset : 0x10 + header_offset + 0x100]

    bit_pos = len(buf) - 0x100 - 1
    pool = 0
    left = 0

    def get_bits(count: int) -> int:
        nonlocal bit_pos, pool, left
        res = 0
        produced = 0
        while produced < count:
            if left == 0:
                pool = buf[bit_pos]
                bit_pos -= 1
                left = 8
            take = min(left, count - produced)
            res = (res << take) | ((pool >> (left - take)) & ((1 << take) - 1))
            left -= take
            produced += take
        return res

    output = 0
    end = 0x100 + uncomp_size - 1
    lens = (2, 3, 5, 8)
    while output < uncomp_size:
        if get_bits(1) > 0:
            back_off = end - output + get_bits(13) + 3
            length = 3
            lvl = 0
            for lvl in range(4):
                lv = get_bits(lens[lvl])
                length += lv
                if lv != ((1 << lens[lvl]) - 1):
                    break
            else:
                while True:
                    lv = get_bits(8)
                    length += lv
                    if lv != 0xFF:
                        break
            for _ in range(length):
                result[end - output] = result[back_off]
                back_off -= 1
                output += 1
        else:
            result[end - output] = get_bits(8)
            output += 1

    return bytes(result)


def iter_cpk_entries(cpk_path: str | Path) -> Iterator[tuple[str, bytes]]:
    """Yield (relative_path, file_bytes) for every entry in a CPK archive."""
    buf = Path(cpk_path).read_bytes()
    if buf[:4] != b"CPK ":
        raise ValueError(f"Not a valid CPK file: {cpk_path}")

    info_size = struct.unpack_from("<I", buf, 0x08)[0]
    info = _parse_utf(buf[0x10 : 0x10 + info_size])[0]
    toc_offset = int(info.get("TocOffset") or 0)
    toc_size = int(info.get("TocSize") or 0)
    if not toc_offset or not toc_size:
        return

    toc = _parse_utf(buf[toc_offset + 0x10 : toc_offset + 0x10 + toc_size])
    for item in toc:
        dir_name = item.get("DirName") or ""
        file_name = item.get("FileName") or ""
        rel = f"{dir_name}/{file_name}".lstrip("/")
        file_off = toc_offset + int(item["FileOffset"])
        file_size = int(item["FileSize"])
        data = _decompress_crilayla(buf[file_off : file_off + file_size])
        yield rel, data
