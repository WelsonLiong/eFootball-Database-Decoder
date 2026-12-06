//! Self-contained CriWare CPK reader for eFootball database archives.
//! Supports encrypted @UTF tables (0x5F / * 0x15 XOR) and CRILAYLA decompression.

use std::collections::HashMap;
use std::path::Path;

const UTF_MAGIC: &[u8; 4] = b"@UTF";
const CRILAYLA_MAGIC: &[u8; 8] = b"CRILAYLA";

#[derive(Debug, Clone)]
#[allow(dead_code)]
enum UtfValue {
    Int(i64),
    UInt(u64),
    Float(f32),
    Str(String),
    Bytes(Vec<u8>),
    Null,
}

impl UtfValue {
    fn as_u64(&self) -> Option<u64> {
        match *self {
            UtfValue::UInt(v) => Some(v),
            UtfValue::Int(v) if v >= 0 => Some(v as u64),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            UtfValue::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

fn decrypt_utf(buf: &[u8]) -> Result<Vec<u8>, String> {
    if buf.len() < 4 {
        return Err("Truncated @UTF table in CPK".to_string());
    }
    if &buf[..4] == UTF_MAGIC {
        return Ok(buf.to_vec());
    }
    let mut out = buf.to_vec();
    let mut m: u8 = 0x5F;
    for b in &mut out {
        *b ^= m;
        m = m.wrapping_mul(0x15);
    }
    if &out[..4] != UTF_MAGIC {
        return Err("Invalid or unsupported @UTF table in CPK".to_string());
    }
    Ok(out)
}

fn read_be_u16(buf: &[u8], off: usize) -> Result<u16, String> {
    let s = buf
        .get(off..off + 2)
        .ok_or_else(|| "Unexpected EOF reading u16 in @UTF".to_string())?;
    Ok(u16::from_be_bytes([s[0], s[1]]))
}

fn read_be_u32(buf: &[u8], off: usize) -> Result<u32, String> {
    let s = buf
        .get(off..off + 4)
        .ok_or_else(|| "Unexpected EOF reading u32 in @UTF".to_string())?;
    Ok(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_be_u64(buf: &[u8], off: usize) -> Result<u64, String> {
    let s = buf
        .get(off..off + 8)
        .ok_or_else(|| "Unexpected EOF reading u64 in @UTF".to_string())?;
    Ok(u64::from_be_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

fn read_cstr(buf: &[u8], offset: usize) -> String {
    if offset >= buf.len() {
        return String::new();
    }
    let slice = &buf[offset..];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).into_owned()
}

fn read_value(
    buf: &[u8],
    pos: usize,
    ctype: u8,
    strings_offset: usize,
    data_offset: usize,
) -> Result<(UtfValue, usize), String> {
    match ctype {
        0 => Ok((UtfValue::UInt(*buf.get(pos).ok_or("EOF u8")? as u64), pos + 1)),
        1 => Ok((
            UtfValue::Int(*buf.get(pos).ok_or("EOF i8")? as i8 as i64),
            pos + 1,
        )),
        2 => Ok((UtfValue::UInt(read_be_u16(buf, pos)? as u64), pos + 2)),
        3 => Ok((UtfValue::Int(read_be_u16(buf, pos)? as i16 as i64), pos + 2)),
        4 => Ok((UtfValue::UInt(read_be_u32(buf, pos)? as u64), pos + 4)),
        5 => Ok((UtfValue::Int(read_be_u32(buf, pos)? as i32 as i64), pos + 4)),
        6 => Ok((UtfValue::UInt(read_be_u64(buf, pos)?), pos + 8)),
        7 => Ok((UtfValue::Int(read_be_u64(buf, pos)? as i64), pos + 8)),
        8 => Ok((
            UtfValue::Float(f32::from_bits(read_be_u32(buf, pos)?)),
            pos + 4,
        )),
        10 => {
            let off = read_be_u32(buf, pos)? as usize;
            Ok((UtfValue::Str(read_cstr(buf, strings_offset + off)), pos + 4))
        }
        11 => {
            let off = read_be_u32(buf, pos)? as usize;
            let sz = read_be_u32(buf, pos + 4)? as usize;
            let start = data_offset + off;
            let end = (start + sz).min(buf.len());
            Ok((UtfValue::Bytes(buf[start..end].to_vec()), pos + 8))
        }
        _ => Err(format!("Unsupported @UTF column type: {ctype}")),
    }
}

fn parse_utf(raw: &[u8]) -> Result<Vec<HashMap<String, UtfValue>>, String> {
    let buf = decrypt_utf(raw)?;
    let rows_offset = read_be_u32(&buf, 8)? as usize + 8;
    let strings_offset = read_be_u32(&buf, 12)? as usize + 8;
    let data_offset = read_be_u32(&buf, 16)? as usize + 8;
    let col_count = read_be_u16(&buf, 24)? as usize;
    let row_width = read_be_u16(&buf, 26)? as usize;
    let row_count = read_be_u32(&buf, 28)? as usize;

    let mut pos = 32usize;
    let mut cols: Vec<(String, u8, u8, UtfValue)> = Vec::with_capacity(col_count);
    for _ in 0..col_count {
        let flags = *buf.get(pos).ok_or("EOF column flags")?;
        pos += 1;
        let name_off = read_be_u32(&buf, pos)? as usize;
        pos += 4;
        let name = read_cstr(&buf, strings_offset + name_off);
        let storage = flags & 0xF0;
        let ctype = flags & 0x0F;
        let const_val = if storage == 0x30 {
            let (v, next) = read_value(&buf, pos, ctype, strings_offset, data_offset)?;
            pos = next;
            v
        } else {
            UtfValue::Null
        };
        cols.push((name, storage, ctype, const_val));
    }

    let mut rows = Vec::with_capacity(row_count);
    for r in 0..row_count {
        let mut rpos = rows_offset + r * row_width;
        let mut row = HashMap::with_capacity(col_count);
        for (name, storage, ctype, const_val) in &cols {
            let val = if *storage == 0x50 {
                let (v, next) = read_value(&buf, rpos, *ctype, strings_offset, data_offset)?;
                rpos = next;
                v
            } else if *storage == 0x30 {
                const_val.clone()
            } else {
                UtfValue::Null
            };
            row.insert(name.clone(), val);
        }
        rows.push(row);
    }

    Ok(rows)
}

fn decompress_crilayla(buf: &[u8]) -> Vec<u8> {
    if buf.len() < 16 || &buf[..8] != CRILAYLA_MAGIC {
        return buf.to_vec();
    }
    let uncomp_size = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]) as usize;
    let header_offset = u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]) as usize;
    let mut result = vec![0u8; uncomp_size + 0x100];
    let hdr_start = 0x10 + header_offset;
    if hdr_start + 0x100 <= buf.len() {
        result[..0x100].copy_from_slice(&buf[hdr_start..hdr_start + 0x100]);
    }

    let mut bit_pos: isize = buf.len() as isize - 0x100 - 1;
    let mut pool: u32 = 0;
    let mut left: u32 = 0;

    let mut get_bits = |count: u32| -> usize {
        let mut res: usize = 0;
        let mut produced: u32 = 0;
        while produced < count {
            if left == 0 {
                pool = if bit_pos >= 0 {
                    buf[bit_pos as usize] as u32
                } else {
                    0
                };
                bit_pos -= 1;
                left = 8;
            }
            let take = left.min(count - produced);
            let bits = (pool >> (left - take)) & ((1u32 << take) - 1);
            res = (res << take) | (bits as usize);
            left -= take;
            produced += take;
        }
        res
    };

    let mut output: usize = 0;
    let end = 0x100 + uncomp_size - 1;
    const LENS: [u32; 4] = [2, 3, 5, 8];
    while output < uncomp_size {
        if get_bits(1) > 0 {
            let mut back_off = end - output + get_bits(13) + 3;
            let mut length = 3usize;
            let mut maxed = true;
            for &bits in &LENS {
                let lv = get_bits(bits);
                length += lv;
                if lv != ((1usize << bits) - 1) {
                    maxed = false;
                    break;
                }
            }
            if maxed {
                loop {
                    let lv = get_bits(8);
                    length += lv;
                    if lv != 0xFF {
                        break;
                    }
                }
            }
            for _ in 0..length {
                if output >= uncomp_size {
                    break;
                }
                result[end - output] = result[back_off];
                back_off -= 1;
                output += 1;
            }
        } else {
            result[end - output] = get_bits(8) as u8;
            output += 1;
        }
    }

    result
}

pub fn read_cpk_entries(cpk_path: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let buf = std::fs::read(cpk_path)
        .map_err(|e| format!("Failed to read CPK {}: {e}", cpk_path.display()))?;
    if buf.len() < 16 || &buf[..4] != b"CPK " {
        return Err(format!("Not a valid CPK file: {}", cpk_path.display()));
    }

    let info_size = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]) as usize;
    let info_rows = parse_utf(&buf[0x10..0x10 + info_size])?;
    let info = info_rows
        .first()
        .ok_or_else(|| "Empty CPK header table".to_string())?;

    let toc_offset = info.get("TocOffset").and_then(UtfValue::as_u64).unwrap_or(0) as usize;
    let toc_size = info.get("TocSize").and_then(UtfValue::as_u64).unwrap_or(0) as usize;
    if toc_offset == 0 || toc_size == 0 {
        return Ok(Vec::new());
    }

    let toc = parse_utf(&buf[toc_offset + 0x10..toc_offset + 0x10 + toc_size])?;
    let mut entries = Vec::with_capacity(toc.len());
    for item in toc {
        let dir_name = item.get("DirName").and_then(UtfValue::as_str).unwrap_or("");
        let file_name = item.get("FileName").and_then(UtfValue::as_str).unwrap_or("");
        let rel = if dir_name.is_empty() {
            file_name.to_string()
        } else {
            format!("{dir_name}/{file_name}").trim_start_matches('/').to_string()
        };
        let file_off = toc_offset
            + item
                .get("FileOffset")
                .and_then(UtfValue::as_u64)
                .ok_or_else(|| "Missing FileOffset in CPK TOC".to_string())? as usize;
        let file_size = item
            .get("FileSize")
            .and_then(UtfValue::as_u64)
            .ok_or_else(|| "Missing FileSize in CPK TOC".to_string())? as usize;
        let end = (file_off + file_size).min(buf.len());
        let data = decompress_crilayla(&buf[file_off..end]);
        entries.push((rel, data));
    }

    Ok(entries)
}
