//! Core encrypted container parser, xorshift128 cipher, and PE key extractor for eFootball.

use flate2::read::ZlibDecoder;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::sync::{OnceLock, RwLock};

pub const CONTAINER_MAGIC: &[u8; 5] = b"WESYS";
pub const HEADER_SIZE: usize = 16;

pub type KeyTriple = (u32, u32, u32);

fn default_key_variants() -> BTreeMap<u8, KeyTriple> {
    BTreeMap::from([
        (0, (0x0000_0000, 0x0000_0000, 0x0000_0000)),
        (1, (0x168E_A000, 0x2E2A_A6F2, 0x0CC8_DCD3)),
        (2, (0xED5B_2960, 0x4A52_3B4E, 0xF3A3_1BAD)),
    ])
}

fn key_store() -> &'static RwLock<BTreeMap<u8, KeyTriple>> {
    static STORE: OnceLock<RwLock<BTreeMap<u8, KeyTriple>>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(default_key_variants()))
}

pub fn get_key_variants() -> BTreeMap<u8, KeyTriple> {
    key_store()
        .read()
        .map(|g| g.clone())
        .unwrap_or_else(|_| default_key_variants())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerHeader {
    pub flag0: u8,
    pub flag1: u8,
    pub flag2: u8,
    pub payload_size: u32,
    pub decompressed_size: u32,
}

impl ContainerHeader {
    pub fn variant(self) -> u8 {
        self.flag1 & 0x0F
    }

    pub fn is_compressed(self) -> bool {
        (self.flag2 & 0x01) != 0
    }

    pub fn is_encrypted(self) -> bool {
        ((self.flag2 >> 1) & 0x01) != 0
    }
}

pub fn is_container(data: &[u8]) -> bool {
    data.len() >= HEADER_SIZE && &data[3..8] == CONTAINER_MAGIC
}

pub fn parse_header(data: &[u8]) -> Result<ContainerHeader, String> {
    if data.len() < HEADER_SIZE {
        return Err(format!(
            "Data too short for header ({} < {})",
            data.len(),
            HEADER_SIZE
        ));
    }
    if &data[3..8] != CONTAINER_MAGIC {
        return Err(format!("Invalid container magic: {:?}", &data[3..8]));
    }
    let payload_size = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
    let decompressed_size = u32::from_le_bytes([data[12], data[13], data[14], data[15]]);
    Ok(ContainerHeader {
        flag0: data[0],
        flag1: data[1],
        flag2: data[2],
        payload_size,
        decompressed_size,
    })
}

/// Apply the 32-bit word xorshift128 XOR keystream to `payload`.
/// Trailing 1-3 bytes beyond the last full 32-bit word remain untouched,
/// matching the native eFootball loader.
pub fn xorshift128_xor(
    payload: &[u8],
    payload_size: u32,
    decompressed_size: u32,
    constants: KeyTriple,
) -> Vec<u8> {
    let word_count = (payload_size >> 2) as usize;
    let mut buf = payload.to_vec();
    if word_count == 0 {
        return buf;
    }

    let (mut x, mut y, mut z) = constants;
    let mut w = (decompressed_size.wrapping_shl(16)) | payload_size;

    for i in 0..word_count {
        let t = x ^ (x << 11);
        x = y;
        y = z;
        z = w;
        let eax = (w >> 11) ^ t;
        let eax = (eax >> 8) ^ t;
        w ^= eax;

        let off = i * 4;
        let word = u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]) ^ w;
        buf[off..off + 4].copy_from_slice(&word.to_le_bytes());
    }

    buf
}

pub fn unpack_container(data: &[u8]) -> Result<(ContainerHeader, Vec<u8>), String> {
    unpack_container_with(data, None, None, true)
}

pub fn unpack_container_with(
    data: &[u8],
    variant_override: Option<u8>,
    constants_override: Option<KeyTriple>,
    strict_size: bool,
) -> Result<(ContainerHeader, Vec<u8>), String> {
    let hdr = parse_header(data)?;
    let total = HEADER_SIZE + hdr.payload_size as usize;
    if data.len() < total {
        return Err(format!(
            "Truncated payload: expected {} bytes, got {}",
            total,
            data.len()
        ));
    }

    let mut payload = data[HEADER_SIZE..total].to_vec();

    if hdr.is_encrypted() {
        let consts = if let Some(c) = constants_override {
            c
        } else {
            let variant = variant_override.unwrap_or_else(|| hdr.variant());
            let map = get_key_variants();
            *map.get(&variant).ok_or_else(|| {
                format!(
                    "Unknown key variant {} (flag1=0x{:02X}); try updating keys from eFootball.exe.",
                    variant, hdr.flag1
                )
            })?
        };
        payload = xorshift128_xor(&payload, hdr.payload_size, hdr.decompressed_size, consts);
    }

    let out = if hdr.is_compressed() {
        let mut decoder = ZlibDecoder::new(payload.as_slice());
        let mut dec = Vec::with_capacity(hdr.decompressed_size as usize);
        decoder
            .read_to_end(&mut dec)
            .map_err(|e| format!("zlib decompression failed: {e}"))?;
        dec
    } else {
        payload
    };

    if strict_size && out.len() != hdr.decompressed_size as usize {
        return Err(format!(
            "Decompressed size mismatch: header={}, actual={}",
            hdr.decompressed_size,
            out.len()
        ));
    }

    Ok((hdr, out))
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ExtractedKeysInfo {
    pub exe_path: String,
    pub header_check_offsets: Vec<String>,
    pub cipher_loop_offset: Option<String>,
    pub variants: BTreeMap<u8, [String; 3]>,
    #[serde(skip_serializing)]
    pub variants_int: BTreeMap<u8, KeyTriple>,
}

fn find_all_subslices(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut start = 0;
    while start + needle.len() <= haystack.len() {
        if let Some(pos) = haystack[start..]
            .windows(needle.len())
            .position(|w| w == needle)
        {
            out.push(start + pos);
            start += pos + 1;
        } else {
            break;
        }
    }
    out
}

pub fn extract_keys_from_exe(exe_path: &Path) -> Result<ExtractedKeysInfo, String> {
    let exe_bytes =
        std::fs::read(exe_path).map_err(|e| format!("Failed to read {}: {e}", exe_path.display()))?;

    let loop_sig = b"\xc1\xe8\x0b\x33\xc1\xc1\xe8\x08\x33\xc1\x33\xd0";
    let check_sig = b"\x81\xe9WESY\x75\x07\x0f\xb6\x48\x07\x83\xe9S";

    let check_offsets = find_all_subslices(&exe_bytes, check_sig);
    let loop_matches = find_all_subslices(&exe_bytes, loop_sig);
    if loop_matches.is_empty() {
        return Err("Could not locate encryption routine in eFootball.exe.".to_string());
    }

    let mut extracted: BTreeMap<u8, KeyTriple> = BTreeMap::new();
    let mut matched_loop_offset: Option<usize> = None;

    for &loop_off in &loop_matches {
        let win_start = loop_off.saturating_sub(160);
        let window = &exe_bytes[win_start..loop_off];

        // Match: 3C <variant:1> 75 <rel8:1> 41 B8 <x0:4> 41 BA <y0:4> 41 BB <z0:4> (22 bytes)
        let mut hits = Vec::new();
        if window.len() >= 22 {
            for i in 0..=(window.len() - 22) {
                if window[i] == 0x3C
                    && window[i + 2] == 0x75
                    && window[i + 4] == 0x41
                    && window[i + 5] == 0xB8
                    && window[i + 10] == 0x41
                    && window[i + 11] == 0xBA
                    && window[i + 16] == 0x41
                    && window[i + 17] == 0xBB
                {
                    let variant = window[i + 1];
                    let x0 = u32::from_le_bytes([
                        window[i + 6],
                        window[i + 7],
                        window[i + 8],
                        window[i + 9],
                    ]);
                    let y0 = u32::from_le_bytes([
                        window[i + 12],
                        window[i + 13],
                        window[i + 14],
                        window[i + 15],
                    ]);
                    let z0 = u32::from_le_bytes([
                        window[i + 18],
                        window[i + 19],
                        window[i + 20],
                        window[i + 21],
                    ]);
                    hits.push((variant, (x0, y0, z0)));
                }
            }
        }

        if !hits.is_empty() {
            matched_loop_offset = Some(loop_off);
            let has_zero_init = window
                .windows(9)
                .any(|w| w == b"\x45\x8b\xc5\x45\x8b\xd5\x45\x8b\xdd")
                || window.windows(2).any(|w| w == b"\x45\x33");
            if has_zero_init {
                extracted.insert(0, (0, 0, 0));
            }
            for (v, triple) in hits {
                extracted.insert(v, triple);
            }
            break;
        }
    }

    if extracted.is_empty() {
        return Err(
            "Found cipher loop but could not read key constants from eFootball.exe.".to_string(),
        );
    }

    let variants = extracted
        .iter()
        .map(|(&k, &(x, y, z))| {
            (
                k,
                [
                    format!("0x{x:08X}"),
                    format!("0x{y:08X}"),
                    format!("0x{z:08X}"),
                ],
            )
        })
        .collect();

    Ok(ExtractedKeysInfo {
        exe_path: exe_path.display().to_string(),
        header_check_offsets: check_offsets.into_iter().map(|x| format!("0x{x:x}")).collect(),
        cipher_loop_offset: matched_loop_offset.map(|x| format!("0x{x:x}")),
        variants,
        variants_int: extracted,
    })
}

pub fn load_keys_from_exe(exe_path: &Path) -> Result<ExtractedKeysInfo, String> {
    let info = extract_keys_from_exe(exe_path)?;
    if let Ok(mut guard) = key_store().write() {
        for (&k, &v) in &info.variants_int {
            guard.insert(k, v);
        }
    }
    Ok(info)
}
