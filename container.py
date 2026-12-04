"""Core encrypted container parser, cipher, and PE key extractor for eFootball."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
import re
import struct
import zlib

CONTAINER_MAGIC = b"WESYS"
HEADER_SIZE = 16
HEADER_STRUCT = struct.Struct("<BBB5sII")

# Cipher state constants (x0, y0, z0) selected by (header[1] & 0x0F).
KEY_VARIANTS: dict[int, tuple[int, int, int]] = {
    0: (0x00000000, 0x00000000, 0x00000000),
    1: (0x168EA000, 0x2E2AA6F2, 0x0CC8DCD3),
    2: (0xED5B2960, 0x4A523B4E, 0xF3A31BAD),
}


@dataclass(frozen=True)
class ContainerHeader:
    """Parsed 16-byte game container header."""

    flag0: int
    flag1: int
    flag2: int
    payload_size: int
    decompressed_size: int

    @property
    def variant(self) -> int:
        return self.flag1 & 0x0F

    @property
    def is_compressed(self) -> bool:
        return bool(self.flag2 & 0x01)

    @property
    def is_encrypted(self) -> bool:
        return bool((self.flag2 >> 1) & 0x01)


def is_container(data: bytes) -> bool:
    """Return True if data starts with a valid 16-byte eFootball container header."""
    return len(data) >= HEADER_SIZE and data[3:8] == CONTAINER_MAGIC


def parse_header(data: bytes) -> ContainerHeader:
    """Parse and validate a 16-byte container header."""
    if len(data) < HEADER_SIZE:
        raise ValueError(f"Data too short for header ({len(data)} < {HEADER_SIZE})")
    flag0, flag1, flag2, magic, payload_size, dec_size = HEADER_STRUCT.unpack_from(data, 0)
    if magic != CONTAINER_MAGIC:
        raise ValueError(f"Invalid container magic: {magic!r}")
    return ContainerHeader(
        flag0=flag0,
        flag1=flag1,
        flag2=flag2,
        payload_size=payload_size,
        decompressed_size=dec_size,
    )


def xorshift128_xor(
    payload: bytes,
    payload_size: int,
    decompressed_size: int,
    constants: tuple[int, int, int],
) -> bytes:
    """Apply the 32-bit word xorshift128 XOR keystream to payload.

    Trailing 1-3 bytes beyond the last full 32-bit word remain untouched,
    matching the native eFootball loader.
    """
    word_count = payload_size >> 2
    if word_count == 0:
        return payload

    x, y, z = constants
    w = (((decompressed_size << 16) & 0xFFFFFFFF) | payload_size) & 0xFFFFFFFF

    buf = bytearray(payload)
    for i in range(word_count):
        t = (x ^ ((x << 11) & 0xFFFFFFFF)) & 0xFFFFFFFF
        x, y, z = y, z, w
        eax = ((w >> 11) ^ t) & 0xFFFFFFFF
        eax = ((eax >> 8) ^ t) & 0xFFFFFFFF
        w = (w ^ eax) & 0xFFFFFFFF

        off = i * 4
        word = int.from_bytes(buf[off : off + 4], "little") ^ w
        buf[off : off + 4] = word.to_bytes(4, "little")

    return bytes(buf)


def unpack_container(
    data: bytes,
    *,
    variant_override: int | None = None,
    constants_override: tuple[int, int, int] | None = None,
    strict_size: bool = True,
) -> tuple[ContainerHeader, bytes]:
    """Decrypt and decompress an eFootball container, returning (header, raw_bytes)."""
    hdr = parse_header(data)
    if len(data) < HEADER_SIZE + hdr.payload_size:
        raise ValueError(
            f"Truncated payload: expected {HEADER_SIZE + hdr.payload_size} bytes, got {len(data)}"
        )

    payload = data[HEADER_SIZE : HEADER_SIZE + hdr.payload_size]

    if hdr.is_encrypted:
        if constants_override is not None:
            consts = constants_override
        else:
            variant = hdr.variant if variant_override is None else variant_override
            if variant not in KEY_VARIANTS:
                raise ValueError(
                    f"Unknown key variant {variant} (flag1=0x{hdr.flag1:02X}); "
                    "try updating keys from eFootball.exe."
                )
            consts = KEY_VARIANTS[variant]
        payload = xorshift128_xor(payload, hdr.payload_size, hdr.decompressed_size, consts)

    out = zlib.decompress(payload) if hdr.is_compressed else payload

    if strict_size and len(out) != hdr.decompressed_size:
        raise ValueError(
            f"Decompressed size mismatch: header={hdr.decompressed_size}, actual={len(out)}"
        )

    return hdr, out


def extract_keys_from_exe(exe_path: str | Path) -> dict:
    """Scan eFootball.exe for the xorshift128 cipher loop and extract its key constants."""
    exe_bytes = Path(exe_path).read_bytes()

    loop_sig = re.compile(rb"\xc1\xe8\x0b\x33\xc1\xc1\xe8\x08\x33\xc1\x33\xd0")
    check_sig = re.compile(rb"\x81\xe9WESY\x75\x07\x0f\xb6\x48\x07\x83\xe9S")

    check_offsets = [m.start() for m in check_sig.finditer(exe_bytes)]
    loop_matches = [m.start() for m in loop_sig.finditer(exe_bytes)]
    if not loop_matches:
        raise RuntimeError("Could not locate encryption routine in eFootball.exe.")

    extracted: dict[int, tuple[int, int, int]] = {}
    matched_loop_offset: int | None = None

    variant_branch_re = re.compile(
        rb"\x3c(.)\x75.\x41\xb8(.{4})\x41\xba(.{4})\x41\xbb(.{4})",
        re.DOTALL,
    )

    for loop_off in loop_matches:
        window = exe_bytes[max(0, loop_off - 160) : loop_off]
        hits = list(variant_branch_re.finditer(window))
        if hits:
            matched_loop_offset = loop_off
            if b"\x45\x8b\xc5\x45\x8b\xd5\x45\x8b\xdd" in window or b"\x45\x33" in window:
                extracted[0] = (0, 0, 0)
            for m in hits:
                variant = m.group(1)[0]
                x0 = int.from_bytes(m.group(2), "little")
                y0 = int.from_bytes(m.group(3), "little")
                z0 = int.from_bytes(m.group(4), "little")
                extracted[variant] = (x0, y0, z0)
            break

    if not extracted:
        raise RuntimeError("Found cipher loop but could not read key constants from eFootball.exe.")

    return {
        "exe_path": str(exe_path),
        "header_check_offsets": [hex(x) for x in check_offsets],
        "cipher_loop_offset": hex(matched_loop_offset) if matched_loop_offset is not None else None,
        "variants": {
            k: tuple(f"0x{v:08X}" for v in vals) for k, vals in sorted(extracted.items())
        },
        "variants_int": dict(sorted(extracted.items())),
    }


def load_keys_from_exe(exe_path: str | Path) -> dict:
    """Extract keys from eFootball.exe and update KEY_VARIANTS in memory."""
    info = extract_keys_from_exe(exe_path)
    for k, v in info["variants_int"].items():
        KEY_VARIANTS[k] = v
    return info
