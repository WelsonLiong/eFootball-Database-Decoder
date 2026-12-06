//! High-level eFootball database extractor and multi-format exporter (CSV, JSON, TXT, Raw .bin).

use crate::container::{is_container, load_keys_from_exe, unpack_container};
use crate::cpk_reader::read_cpk_entries;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

pub const MODEL_HASH: &str = "0a90845e166926abb3b340e412be40478ef9136e0571a7d5971aed2fcd6e90d7";

pub const PLAYER_STRIDE: usize = 392;
pub const TEAM_STRIDE: usize = 1600;
pub const SPECIAL_TEAM_STRIDE: usize = 168;
pub const ASSIGNMENT_STRIDE: usize = 24;
pub const COACH_STRIDE: usize = 176;
pub const COMPETITION_STRIDE: usize = 2472;
pub const STADIUM_STRIDE: usize = 1096;
pub const COUNTRY_STRIDE: usize = 1488;
pub const MODEL_STRIDE: usize = 16;
pub const COACH_VARIATION_STRIDE: usize = 160;
pub const DERBY_STRIDE: usize = 12;
pub const COMPETITION_ENTRY_STRIDE: usize = 12;
pub const CATEGORY_TEAM_LIST_STRIDE: usize = 12;
pub const BOOTS_STRIDE: usize = 304;
pub const BALL_STRIDE: usize = 188;
pub const GLOVE_STRIDE: usize = 204;
pub const EQUIPMENT_LINK_STRIDE: usize = 16;
pub const SPECIAL_ASSIGNMENT_KIND_STRIDE: usize = 136;
pub const DELETE_LIST_STRIDE: usize = 8;

const POSITIONS: [&str; 13] = [
    "GK", "CB", "LB", "RB", "DMF", "CMF", "LMF", "RMF", "AMF", "LWF", "RWF", "SS", "CF",
];

pub const ALL_TABLES: &[(&str, &str)] = &[
    // Core 9
    ("players", "Players"),
    ("teams", "Teams"),
    ("special_teams", "Special Teams"),
    ("player_assignments", "Player Assignments"),
    ("coaches", "Coaches"),
    ("competitions", "Competitions"),
    ("stadiums", "Stadiums"),
    ("countries", "Countries"),
    ("player_models", "Face / Model IDs"),
    // Teams & Competitions
    ("derbies", "Derbies"),
    ("competition_entries", "Competition Entries"),
    ("category_team_lists", "Category Team Lists"),
    // Equipment & Player Gear
    ("boots", "Boots"),
    ("gloves", "Gloves"),
    ("balls", "Balls"),
    ("player_boots", "Player Boots"),
    ("player_gloves", "Player Gloves"),
    ("playercard_conv", "Playercard Filenames"),
    // Variations & Removals
    ("coach_variations", "Coach Variations"),
    ("special_assignment_kinds", "Assignment Kinds"),
    ("deleted_players", "Deleted Players"),
    ("deleted_coaches", "Deleted Coaches"),
];

pub const DEFAULT_TABLES: &[&str] = &[
    "players",
    "teams",
    "special_teams",
    "player_assignments",
    "coaches",
    "competitions",
    "stadiums",
    "countries",
    "player_models",
];

pub fn pes_path_hash(rel_path: &str) -> String {
    let norm = rel_path.replace('\\', "/").to_ascii_uppercase();
    let digest = Sha256::digest(norm.as_bytes());
    let mut s = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

struct TableSpec {
    key: &'static str,
    hash: String,
    raw_name: &'static str,
}

fn table_specs() -> Vec<TableSpec> {
    vec![
        TableSpec { key: "players", hash: pes_path_hash("common/etc/pesdb/Player.bin"), raw_name: "Player.bin" },
        TableSpec { key: "teams", hash: pes_path_hash("common/etc/pesdb/Team.bin"), raw_name: "Team.bin" },
        TableSpec { key: "special_teams", hash: pes_path_hash("common/etc/pesdb/PlayerVariationDetail.bin"), raw_name: "SpecialTeams.bin" },
        TableSpec { key: "player_assignments", hash: pes_path_hash("common/etc/pesdb/PlayerAssignment.bin"), raw_name: "PlayerAssignment.bin" },
        TableSpec { key: "coaches", hash: pes_path_hash("common/etc/pesdb/Coach.bin"), raw_name: "Coach.bin" },
        TableSpec { key: "competitions", hash: pes_path_hash("common/etc/pesdb/CompetitionUnit.bin"), raw_name: "Competition.bin" },
        TableSpec { key: "stadiums", hash: pes_path_hash("common/etc/pesdb/Stadium.bin"), raw_name: "Stadium.bin" },
        TableSpec { key: "countries", hash: pes_path_hash("common/etc/pesdb/Country.bin"), raw_name: "Country.bin" },
        TableSpec { key: "player_models", hash: MODEL_HASH.to_string(), raw_name: "PlayerModels.bin" },
        TableSpec { key: "coach_variations", hash: pes_path_hash("common/etc/pesdb/CoachVariationDetail.bin"), raw_name: "CoachVariationDetail.bin" },
        TableSpec { key: "derbies", hash: pes_path_hash("common/etc/pesdb/Derby.bin"), raw_name: "Derby.bin" },
        TableSpec { key: "competition_entries", hash: pes_path_hash("common/etc/pesdb/CompetitionEntry.bin"), raw_name: "CompetitionEntry.bin" },
        TableSpec { key: "category_team_lists", hash: pes_path_hash("common/etc/pesdb/CategoryTeamList.bin"), raw_name: "CategoryTeamList.bin" },
        TableSpec { key: "boots", hash: pes_path_hash("common/etc/pesdb/Boots.bin"), raw_name: "Boots.bin" },
        TableSpec { key: "balls", hash: pes_path_hash("common/etc/pesdb/Ball.bin"), raw_name: "Ball.bin" },
        TableSpec { key: "gloves", hash: pes_path_hash("common/etc/pesdb/Glove.bin"), raw_name: "Glove.bin" },
        TableSpec { key: "player_boots", hash: pes_path_hash("common/etc/appearance/BootsList.bin"), raw_name: "BootsList.bin" },
        TableSpec { key: "player_gloves", hash: pes_path_hash("common/etc/appearance/GloveList.bin"), raw_name: "GloveList.bin" },
        TableSpec { key: "playercard_conv", hash: pes_path_hash("common/etc/playercard/filenameConvTable.csv"), raw_name: "filenameConvTable.csv" },
        TableSpec { key: "special_assignment_kinds", hash: pes_path_hash("common/etc/pesdb/SpecialPlayerAssignmentKind.bin"), raw_name: "SpecialPlayerAssignmentKind.bin" },
        TableSpec { key: "deleted_players", hash: pes_path_hash("common/etc/pesdb/PlayerDeleteList.bin"), raw_name: "PlayerDeleteList.bin" },
        TableSpec { key: "deleted_coaches", hash: pes_path_hash("common/etc/pesdb/CoachDeleteList.bin"), raw_name: "CoachDeleteList.bin" },
    ]
}

#[derive(Debug, Clone)]
pub enum CellValue {
    Int(u64),
    Bool(bool),
    Str(String),
}

impl CellValue {
    fn as_display(&self) -> String {
        match self {
            CellValue::Int(v) => v.to_string(),
            CellValue::Bool(v) => if *v { "True" } else { "False" }.to_string(),
            CellValue::Str(s) => s.clone(),
        }
    }

    fn to_json_value(&self) -> serde_json::Value {
        match self {
            CellValue::Int(v) => serde_json::Value::from(*v),
            CellValue::Bool(v) => serde_json::Value::from(*v),
            CellValue::Str(s) => serde_json::Value::from(s.as_str()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TableData {
    pub columns: Vec<&'static str>,
    pub rows: Vec<Vec<CellValue>>,
}

#[derive(Debug, Clone)]
pub struct ExtractOptions {
    pub export_csv: bool,
    pub export_json: bool,
    pub export_txt: bool,
    pub export_raw_bin: bool,
    pub tables: Option<HashSet<String>>,
    pub include_japanese: bool,
    pub include_all_raw_bins: bool,
    pub auto_load_keys: bool,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            export_csv: true,
            export_json: false,
            export_txt: false,
            export_raw_bin: false,
            tables: None,
            include_japanese: false,
            include_all_raw_bins: false,
            auto_load_keys: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExtractResult {
    pub counts: BTreeMap<String, usize>,
    pub decrypted_count: usize,
    pub files_written: Vec<PathBuf>,
    pub output_dir: PathBuf,
}

pub fn get_default_output_dir() -> PathBuf {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;
        if let Ok(hkcu) = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders")
        {
            if let Ok(raw_docs) = hkcu.get_value::<String, _>("Personal") {
                let expanded = if let Some(rest) = raw_docs.strip_prefix("%USERPROFILE%") {
                    if let Ok(up) = std::env::var("USERPROFILE") {
                        format!("{up}{rest}")
                    } else {
                        raw_docs
                    }
                } else {
                    raw_docs
                };
                let docs = PathBuf::from(expanded);
                if docs.is_dir() {
                    return docs.join("eFootball Database Decoder");
                }
            }
        }
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join("Documents").join("eFootball Database Decoder")
}

fn is_valid_install_dir(path: &Path) -> bool {
    let cpk_dir = path.join("cpk");
    if !cpk_dir.is_dir() {
        return false;
    }
    fs::read_dir(&cpk_dir)
        .ok()
        .map(|it| {
            it.flatten().any(|e| {
                let n = e.file_name().to_string_lossy().to_ascii_lowercase();
                n.starts_with("dt200") && n.ends_with(".cpk")
            })
        })
        .unwrap_or(false)
}

#[cfg(windows)]
fn scan_steam_registry_and_libraries() -> Vec<PathBuf> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    let mut candidates = Vec::new();
    for sub in [
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 1665460",
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 1665460",
    ] {
        if let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(sub) {
            if let Ok(loc) = k.get_value::<String, _>("InstallLocation") {
                candidates.push(PathBuf::from(loc));
            }
        }
    }

    let mut steam_roots = Vec::new();
    if let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Valve\Steam") {
        if let Ok(v) = k.get_value::<String, _>("SteamPath") {
            steam_roots.push(PathBuf::from(v));
        }
    }
    for sub in [r"SOFTWARE\WOW6432Node\Valve\Steam", r"SOFTWARE\Valve\Steam"] {
        if let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(sub) {
            if let Ok(v) = k.get_value::<String, _>("InstallPath") {
                steam_roots.push(PathBuf::from(v));
            }
        }
    }

    for root in steam_roots {
        candidates.push(root.join("steamapps").join("common").join("eFootball"));
        let vdf = root.join("steamapps").join("libraryfolders.vdf");
        if let Ok(content) = fs::read_to_string(vdf) {
            for line in content.lines() {
                let trimmed = line.trim();
                if let Some(rest) = trimmed.strip_prefix("\"path\"") {
                    let rest = rest.trim();
                    if let Some(inner) = rest.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                        let lib = PathBuf::from(inner.replace("\\\\", "\\"));
                        candidates.push(lib.join("steamapps").join("common").join("eFootball"));
                    }
                }
            }
        }
    }
    candidates
}

#[cfg(not(windows))]
fn scan_steam_registry_and_libraries() -> Vec<PathBuf> {
    Vec::new()
}

pub fn find_efootball_install() -> Option<PathBuf> {
    let mut candidates = scan_steam_registry_and_libraries();
    for letter in 'C'..='Z' {
        let drive = PathBuf::from(format!("{letter}:\\"));
        if !drive.exists() {
            continue;
        }
        candidates.push(drive.join(r"SteamLibrary\steamapps\common\eFootball"));
        candidates.push(drive.join(r"Program Files (x86)\Steam\steamapps\common\eFootball"));
        candidates.push(drive.join(r"Program Files\Steam\steamapps\common\eFootball"));
        candidates.push(drive.join(r"Steam\steamapps\common\eFootball"));
        candidates.push(drive.join(r"Games\eFootball"));
    }

    let mut seen = HashSet::new();
    for p in candidates {
        let resolved = fs::canonicalize(&p).unwrap_or(p);
        if seen.insert(resolved.clone()) && is_valid_install_dir(&resolved) {
            // Strip \\?\ prefix on Windows for clean display
            let s = resolved.to_string_lossy();
            if let Some(stripped) = s.strip_prefix(r"\\?\") {
                return Some(PathBuf::from(stripped));
            }
            return Some(resolved);
        }
    }
    None
}

pub fn validate_game_dir(game_dir: &Path) -> Result<(Option<PathBuf>, Vec<PathBuf>), String> {
    let cpk_dir = game_dir.join("cpk");
    if !cpk_dir.is_dir() {
        return Err(format!(
            "Could not find a 'cpk' folder inside:\n{}\n\nSelect the main eFootball folder that contains 'cpk' and 'eFootball'.",
            game_dir.display()
        ));
    }

    let mut base_cpks = Vec::new();
    let mut patch_cpks = Vec::new();
    let rd = fs::read_dir(&cpk_dir)
        .map_err(|e| format!("Failed to read {}: {e}", cpk_dir.display()))?;
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with("dt200") && name.ends_with(".cpk") {
            base_cpks.push(p);
        } else if name.starts_with("dt8") && name.ends_with(".cpk") {
            patch_cpks.push(p);
        }
    }
    base_cpks.sort();
    patch_cpks.sort();
    let mut cpks = base_cpks;
    cpks.extend(patch_cpks);
    if cpks.is_empty() {
        return Err(format!(
            "No database CPK files (dt200*.cpk / dt8*.cpk) found in {}.",
            cpk_dir.display()
        ));
    }

    let exe_path = game_dir
        .join("eFootball")
        .join("Binaries")
        .join("Win64")
        .join("eFootball.exe");
    Ok((exe_path.is_file().then_some(exe_path), cpks))
}

#[inline]
fn read_u16_le(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

#[inline]
fn read_bits(buf: &[u8], bit_offset: usize, width: usize) -> u32 {
    let mut val = 0u32;
    for i in 0..width {
        let b = bit_offset + i;
        if ((buf[b / 8] >> (b % 8)) & 1) != 0 {
            val |= 1u32 << i;
        }
    }
    val
}

fn read_cstr(buf: &[u8], offset: usize, max_len: usize) -> String {
    if offset >= buf.len() {
        return String::new();
    }
    let end = (offset + max_len).min(buf.len());
    let chunk = &buf[offset..end];
    let nul = chunk.iter().position(|&b| b == 0).unwrap_or(chunk.len());
    String::from_utf8_lossy(&chunk[..nul]).trim().to_string()
}

fn is_printable_ascii(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| (32..127).contains(&b))
}

// Structural fallback detectors
fn looks_like_player_table(raw: &[u8]) -> bool {
    if raw.len() < PLAYER_STRIDE * 100 || raw.len() % PLAYER_STRIDE != 0 {
        return false;
    }
    let rec0 = &raw[..PLAYER_STRIDE];
    let name = read_cstr(rec0, 0x148, 0x40);
    let shirt = read_cstr(rec0, 0x91, 0x2F);
    !name.is_empty() && is_printable_ascii(&shirt)
}

fn looks_like_team_table(raw: &[u8]) -> bool {
    if raw.len() < TEAM_STRIDE * 50 || raw.len() % TEAM_STRIDE != 0 {
        return false;
    }
    let id0 = read_u32_le(raw, 0x0C);
    let id1 = read_u32_le(raw, TEAM_STRIDE + 0x0C);
    let name0 = read_cstr(raw, 0x18C, 0x46);
    id0 == 1 && id1 == 2 && name0.len() >= 3
}

fn looks_like_special_team_table(raw: &[u8]) -> bool {
    if raw.len() < SPECIAL_TEAM_STRIDE * 100 || raw.len() % SPECIAL_TEAM_STRIDE != 0 {
        return false;
    }
    let id0 = read_u32_le(raw, 0x00);
    let base0 = read_u32_le(raw, 0x04);
    let id1 = read_u32_le(raw, SPECIAL_TEAM_STRIDE);
    let name0 = read_cstr(raw, 0x0C, 0x9C);
    let prefix: String = name0.chars().take(8).collect();
    id1 == id0 + 1 && base0 > 0 && name0.len() >= 3 && is_printable_ascii(&prefix)
}

fn looks_like_coach_table(raw: &[u8]) -> bool {
    if raw.len() < COACH_STRIDE * 20 || raw.len() % COACH_STRIDE != 0 {
        return false;
    }
    let name0 = read_cstr(raw, 0x7C, 0x34);
    name0.len() >= 4 && is_printable_ascii(&name0)
}

fn looks_like_stadium_table(raw: &[u8]) -> bool {
    if raw.len() < STADIUM_STRIDE * 5 || raw.len() % STADIUM_STRIDE != 0 {
        return false;
    }
    let name0 = read_cstr(raw, 0x2DC, 0x60);
    name0.len() >= 4 && is_printable_ascii(&name0)
}

fn looks_like_competition_table(raw: &[u8]) -> bool {
    if raw.len() < COMPETITION_STRIDE * 5 || raw.len() % COMPETITION_STRIDE != 0 {
        return false;
    }
    let id0 = read_u16_le(raw, 0x0A);
    let id1 = read_u16_le(raw, COMPETITION_STRIDE + 0x0A);
    let name0 = read_cstr(raw, 0x6F5, 0x60);
    id0 == 1 && id1 == 2 && name0.len() >= 4
}

fn looks_like_country_table(raw: &[u8]) -> bool {
    if raw.len() < COUNTRY_STRIDE * 50 || raw.len() % COUNTRY_STRIDE != 0 {
        return false;
    }
    let name0 = read_cstr(raw, 0x120, 0x40);
    name0 == "Afghanistan" || (name0.len() >= 4 && is_printable_ascii(&name0))
}

// Parsers
pub fn parse_players(raw: &[u8], include_japanese: bool) -> Result<TableData, String> {
    if raw.len() % PLAYER_STRIDE != 0 {
        return Err(format!("Unexpected Player.bin size: {}", raw.len()));
    }
    let mut columns = vec![
        "player_id",
        "commentary_tag",
        "name",
        "shirt_name",
        "position",
        "height_cm",
        "weight_kg",
    ];
    if include_japanese {
        columns.push("japanese_name");
    }
    let count = raw.len() / PLAYER_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * PLAYER_STRIDE..(i + 1) * PLAYER_STRIDE];
        let player_id = read_u32_le(rec, 0x08);
        let pos_idx = read_bits(rec, 548, 4) as usize;
        let pos = POSITIONS
            .get(pos_idx)
            .map(|s| (*s).to_string())
            .unwrap_or_else(|| pos_idx.to_string());
        let mut r = vec![
            CellValue::Int(player_id as u64),
            CellValue::Str(format!("R{player_id:06}")),
            CellValue::Str(read_cstr(rec, 0x148, 0x40)),
            CellValue::Str(read_cstr(rec, 0x91, 0x2F)),
            CellValue::Str(pos),
            CellValue::Int((read_bits(rec, 248, 8) + 100) as u64),
            CellValue::Int((read_bits(rec, 280, 7) + 30) as u64),
        ];
        if include_japanese {
            r.push(CellValue::Str(read_cstr(rec, 0x54, 0x3D)));
        }
        rows.push(r);
    }
    Ok(TableData { columns, rows })
}

pub fn parse_teams(raw: &[u8], include_japanese: bool) -> Result<TableData, String> {
    if raw.len() % TEAM_STRIDE != 0 {
        return Err(format!("Unexpected Team.bin size: {}", raw.len()));
    }
    let mut columns = vec!["team_id", "commentary_tag", "name_en", "abbr"];
    if include_japanese {
        columns.push("name_jp");
    }
    let count = raw.len() / TEAM_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * TEAM_STRIDE..(i + 1) * TEAM_STRIDE];
        let team_id = read_u32_le(rec, 0x0C);
        let mut r = vec![
            CellValue::Int(team_id as u64),
            CellValue::Str(format!("F{team_id:04}")),
            CellValue::Str(read_cstr(rec, 0x18C, 0x46)),
            CellValue::Str(read_cstr(rec, 0x376, 0x10)),
        ];
        if include_japanese {
            r.push(CellValue::Str(read_cstr(rec, 0x74, 0x46)));
        }
        rows.push(r);
    }
    Ok(TableData { columns, rows })
}

pub fn parse_special_teams(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % SPECIAL_TEAM_STRIDE != 0 {
        return Err(format!("Unexpected SpecialTeams.bin size: {}", raw.len()));
    }
    let count = raw.len() / SPECIAL_TEAM_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * SPECIAL_TEAM_STRIDE..(i + 1) * SPECIAL_TEAM_STRIDE];
        rows.push(vec![
            CellValue::Int(read_u32_le(rec, 0x00) as u64),
            CellValue::Int(read_u32_le(rec, 0x04) as u64),
            CellValue::Str(read_cstr(rec, 0x0C, 0x9C)),
        ]);
    }
    Ok(TableData {
        columns: vec!["entry_id", "base_team_id", "name"],
        rows,
    })
}

pub fn parse_player_assignments(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % ASSIGNMENT_STRIDE != 0 {
        return Err(format!("Unexpected PlayerAssignment.bin size: {}", raw.len()));
    }
    let count = raw.len() / ASSIGNMENT_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * ASSIGNMENT_STRIDE..(i + 1) * ASSIGNMENT_STRIDE];
        let role_mask = rec[0x12];
        rows.push(vec![
            CellValue::Int(read_u32_le(rec, 0x00) as u64),
            CellValue::Int(read_u32_le(rec, 0x08) as u64),
            CellValue::Int(read_u32_le(rec, 0x0C) as u64),
            CellValue::Int((rec[0x10] as u64) + 1),
            CellValue::Int((rec[0x11] >> 2) as u64),
            CellValue::Int(role_mask as u64),
            CellValue::Bool(((role_mask >> 5) & 1) != 0),
            CellValue::Bool(((role_mask >> 4) & 1) != 0),
        ]);
    }
    Ok(TableData {
        columns: vec![
            "entry_id",
            "team_id",
            "player_id",
            "shirt_number",
            "order_index",
            "role_mask",
            "is_captain",
            "is_penalty_taker",
        ],
        rows,
    })
}

pub fn parse_coaches(raw: &[u8], include_japanese: bool) -> Result<TableData, String> {
    if raw.len() % COACH_STRIDE != 0 {
        return Err(format!("Unexpected Coach.bin size: {}", raw.len()));
    }
    let mut columns = vec!["coach_id", "name"];
    if include_japanese {
        columns.push("japanese_name");
    }
    let count = raw.len() / COACH_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * COACH_STRIDE..(i + 1) * COACH_STRIDE];
        let mut r = vec![
            CellValue::Int(read_u32_le(rec, 0x00) as u64),
            CellValue::Str(read_cstr(rec, 0x7C, 0x34)),
        ];
        if include_japanese {
            r.push(CellValue::Str(read_cstr(rec, 0x20, 0x2E)));
        }
        rows.push(r);
    }
    Ok(TableData { columns, rows })
}

pub fn parse_competitions(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % COMPETITION_STRIDE != 0 {
        return Err(format!("Unexpected Competition.bin size: {}", raw.len()));
    }
    let count = raw.len() / COMPETITION_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * COMPETITION_STRIDE..(i + 1) * COMPETITION_STRIDE];
        rows.push(vec![
            CellValue::Int(read_u16_le(rec, 0x0A) as u64),
            CellValue::Str(read_cstr(rec, 0x6F5, 0x70)),
        ]);
    }
    Ok(TableData {
        columns: vec!["competition_id", "name_en"],
        rows,
    })
}

pub fn parse_stadiums(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % STADIUM_STRIDE != 0 {
        return Err(format!("Unexpected Stadium.bin size: {}", raw.len()));
    }
    let count = raw.len() / STADIUM_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * STADIUM_STRIDE..(i + 1) * STADIUM_STRIDE];
        rows.push(vec![
            CellValue::Int(read_u16_le(rec, 0x04) as u64),
            CellValue::Str(read_cstr(rec, 0x2DC, 0x80)),
        ]);
    }
    Ok(TableData {
        columns: vec!["stadium_id", "name_en"],
        rows,
    })
}

pub fn parse_countries(raw: &[u8], include_japanese: bool) -> Result<TableData, String> {
    if raw.len() % COUNTRY_STRIDE != 0 {
        return Err(format!("Unexpected Country.bin size: {}", raw.len()));
    }
    let mut columns = vec!["country_id", "name_en"];
    if include_japanese {
        columns.push("name_jp");
    }
    let count = raw.len() / COUNTRY_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * COUNTRY_STRIDE..(i + 1) * COUNTRY_STRIDE];
        let mut r = vec![
            CellValue::Int((read_u16_le(rec, 0x00) & 0x3FF) as u64),
            CellValue::Str(read_cstr(rec, 0x120, 0x50)),
        ];
        if include_japanese {
            r.push(CellValue::Str(read_cstr(rec, 0x4E, 0x42)));
        }
        rows.push(r);
    }
    Ok(TableData { columns, rows })
}

pub fn parse_player_models(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % MODEL_STRIDE != 0 {
        return Err(format!("Unexpected PlayerModels.bin size: {}", raw.len()));
    }
    let count = raw.len() / MODEL_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * MODEL_STRIDE..(i + 1) * MODEL_STRIDE];
        rows.push(vec![
            CellValue::Int(read_u32_le(rec, 0x00) as u64),
            CellValue::Int(read_u32_le(rec, 0x08) as u64),
        ]);
    }
    Ok(TableData {
        columns: vec!["player_id", "model_id"],
        rows,
    })
}

pub fn parse_coach_variations(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % COACH_VARIATION_STRIDE != 0 {
        return Err(format!("Unexpected CoachVariationDetail.bin size: {}", raw.len()));
    }
    let count = raw.len() / COACH_VARIATION_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * COACH_VARIATION_STRIDE..(i + 1) * COACH_VARIATION_STRIDE];
        rows.push(vec![
            CellValue::Int(read_u32_le(rec, 0x00) as u64),
            CellValue::Str(read_cstr(rec, 0x08, COACH_VARIATION_STRIDE - 0x08)),
        ]);
    }
    Ok(TableData {
        columns: vec!["coach_id", "name"],
        rows,
    })
}

pub fn parse_derbies(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % DERBY_STRIDE != 0 {
        return Err(format!("Unexpected Derby.bin size: {}", raw.len()));
    }
    let count = raw.len() / DERBY_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * DERBY_STRIDE..(i + 1) * DERBY_STRIDE];
        rows.push(vec![
            CellValue::Int(read_u16_le(rec, 0x08) as u64),
            CellValue::Int(read_u32_le(rec, 0x00) as u64),
            CellValue::Int(read_u32_le(rec, 0x04) as u64),
        ]);
    }
    Ok(TableData {
        columns: vec!["derby_id", "team_id_1", "team_id_2"],
        rows,
    })
}

pub fn parse_competition_entries(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % COMPETITION_ENTRY_STRIDE != 0 {
        return Err(format!("Unexpected CompetitionEntry.bin size: {}", raw.len()));
    }
    let count = raw.len() / COMPETITION_ENTRY_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * COMPETITION_ENTRY_STRIDE..(i + 1) * COMPETITION_ENTRY_STRIDE];
        rows.push(vec![
            CellValue::Int(read_u16_le(rec, 0x04) as u64),
            CellValue::Int(read_u16_le(rec, 0x06) as u64),
            CellValue::Int(read_u32_le(rec, 0x00) as u64),
        ]);
    }
    Ok(TableData {
        columns: vec!["entry_id", "competition_id", "team_id"],
        rows,
    })
}

pub fn parse_category_team_lists(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % CATEGORY_TEAM_LIST_STRIDE != 0 {
        return Err(format!("Unexpected CategoryTeamList.bin size: {}", raw.len()));
    }
    let count = raw.len() / CATEGORY_TEAM_LIST_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * CATEGORY_TEAM_LIST_STRIDE..(i + 1) * CATEGORY_TEAM_LIST_STRIDE];
        rows.push(vec![
            CellValue::Int(read_u32_le(rec, 0x04) as u64),
            CellValue::Int(read_u32_le(rec, 0x00) as u64),
            CellValue::Int(read_u32_le(rec, 0x08) as u64),
        ]);
    }
    Ok(TableData {
        columns: vec!["category_id", "team_id", "order_index"],
        rows,
    })
}

pub fn parse_boots(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % BOOTS_STRIDE != 0 {
        return Err(format!("Unexpected Boots.bin size: {}", raw.len()));
    }
    let count = raw.len() / BOOTS_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * BOOTS_STRIDE..(i + 1) * BOOTS_STRIDE];
        rows.push(vec![
            CellValue::Int(read_u16_le(rec, 0x00) as u64),
            CellValue::Int(read_u16_le(rec, 0x02) as u64),
            CellValue::Str(read_cstr(rec, 204, 100)),
            CellValue::Str(read_cstr(rec, 104, 100)),
            CellValue::Str(read_cstr(rec, 4, 100)),
        ]);
    }
    Ok(TableData {
        columns: vec!["boots_id", "brand_id", "name", "material", "color"],
        rows,
    })
}

pub fn parse_balls(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % BALL_STRIDE != 0 {
        return Err(format!("Unexpected Ball.bin size: {}", raw.len()));
    }
    let count = raw.len() / BALL_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * BALL_STRIDE..(i + 1) * BALL_STRIDE];
        rows.push(vec![
            CellValue::Int(read_u16_le(rec, 0x00) as u64),
            CellValue::Int(read_u16_le(rec, 0x02) as u64),
            CellValue::Str(read_cstr(rec, 4, BALL_STRIDE - 4)),
        ]);
    }
    Ok(TableData {
        columns: vec!["ball_id", "order_index", "name"],
        rows,
    })
}

pub fn parse_gloves(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % GLOVE_STRIDE != 0 {
        return Err(format!("Unexpected Glove.bin size: {}", raw.len()));
    }
    let count = raw.len() / GLOVE_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * GLOVE_STRIDE..(i + 1) * GLOVE_STRIDE];
        rows.push(vec![
            CellValue::Int(read_u16_le(rec, 0x00) as u64),
            CellValue::Int(read_u16_le(rec, 0x02) as u64),
            CellValue::Str(read_cstr(rec, 104, 100)),
            CellValue::Str(read_cstr(rec, 4, 100)),
        ]);
    }
    Ok(TableData {
        columns: vec!["glove_id", "brand_id", "name", "color"],
        rows,
    })
}

pub fn parse_player_boots(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % EQUIPMENT_LINK_STRIDE != 0 {
        return Err(format!("Unexpected BootsList.bin size: {}", raw.len()));
    }
    let count = raw.len() / EQUIPMENT_LINK_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * EQUIPMENT_LINK_STRIDE..(i + 1) * EQUIPMENT_LINK_STRIDE];
        rows.push(vec![
            CellValue::Int(read_u32_le(rec, 0x00) as u64),
            CellValue::Int(read_u32_le(rec, 0x08) as u64),
        ]);
    }
    Ok(TableData {
        columns: vec!["player_id", "boots_id"],
        rows,
    })
}

pub fn parse_player_gloves(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % EQUIPMENT_LINK_STRIDE != 0 {
        return Err(format!("Unexpected GloveList.bin size: {}", raw.len()));
    }
    let count = raw.len() / EQUIPMENT_LINK_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * EQUIPMENT_LINK_STRIDE..(i + 1) * EQUIPMENT_LINK_STRIDE];
        rows.push(vec![
            CellValue::Int(read_u32_le(rec, 0x00) as u64),
            CellValue::Int(read_u32_le(rec, 0x08) as u64),
        ]);
    }
    Ok(TableData {
        columns: vec!["player_id", "glove_id"],
        rows,
    })
}

pub fn parse_playercard_conv(raw: &[u8]) -> Result<TableData, String> {
    let text = String::from_utf8_lossy(raw);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut rows = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || (idx == 0 && line.to_ascii_lowercase().starts_with("before,")) {
            continue;
        }
        if let Some((before, after)) = line.split_once(',') {
            rows.push(vec![
                CellValue::Str(before.trim().to_string()),
                CellValue::Str(after.trim().to_string()),
            ]);
        }
    }
    Ok(TableData {
        columns: vec!["before", "after"],
        rows,
    })
}

pub fn parse_special_assignment_kinds(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % SPECIAL_ASSIGNMENT_KIND_STRIDE != 0 {
        return Err(format!(
            "Unexpected SpecialPlayerAssignmentKind.bin size: {}",
            raw.len()
        ));
    }
    let count = raw.len() / SPECIAL_ASSIGNMENT_KIND_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rec = &raw[i * SPECIAL_ASSIGNMENT_KIND_STRIDE..(i + 1) * SPECIAL_ASSIGNMENT_KIND_STRIDE];
        rows.push(vec![
            CellValue::Int(read_u32_le(rec, 0x00) as u64),
            CellValue::Str(read_cstr(rec, 0x04, SPECIAL_ASSIGNMENT_KIND_STRIDE - 0x04)),
        ]);
    }
    Ok(TableData {
        columns: vec!["kind_id", "name"],
        rows,
    })
}

pub fn parse_deleted_players(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % DELETE_LIST_STRIDE != 0 {
        return Err(format!("Unexpected PlayerDeleteList.bin size: {}", raw.len()));
    }
    let count = raw.len() / DELETE_LIST_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        rows.push(vec![CellValue::Int(
            read_u32_le(raw, i * DELETE_LIST_STRIDE) as u64,
        )]);
    }
    Ok(TableData {
        columns: vec!["player_id"],
        rows,
    })
}

pub fn parse_deleted_coaches(raw: &[u8]) -> Result<TableData, String> {
    if raw.len() % DELETE_LIST_STRIDE != 0 {
        return Err(format!("Unexpected CoachDeleteList.bin size: {}", raw.len()));
    }
    let count = raw.len() / DELETE_LIST_STRIDE;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        rows.push(vec![CellValue::Int(
            read_u32_le(raw, i * DELETE_LIST_STRIDE) as u64,
        )]);
    }
    Ok(TableData {
        columns: vec!["coach_id"],
        rows,
    })
}

fn parse_table(key: &str, raw: &[u8], include_japanese: bool) -> Result<TableData, String> {
    match key {
        "players" => parse_players(raw, include_japanese),
        "teams" => parse_teams(raw, include_japanese),
        "special_teams" => parse_special_teams(raw),
        "player_assignments" => parse_player_assignments(raw),
        "coaches" => parse_coaches(raw, include_japanese),
        "competitions" => parse_competitions(raw),
        "stadiums" => parse_stadiums(raw),
        "countries" => parse_countries(raw, include_japanese),
        "player_models" => parse_player_models(raw),
        "coach_variations" => parse_coach_variations(raw),
        "derbies" => parse_derbies(raw),
        "competition_entries" => parse_competition_entries(raw),
        "category_team_lists" => parse_category_team_lists(raw),
        "boots" => parse_boots(raw),
        "balls" => parse_balls(raw),
        "gloves" => parse_gloves(raw),
        "player_boots" => parse_player_boots(raw),
        "player_gloves" => parse_player_gloves(raw),
        "playercard_conv" => parse_playercard_conv(raw),
        "special_assignment_kinds" => parse_special_assignment_kinds(raw),
        "deleted_players" => parse_deleted_players(raw),
        "deleted_coaches" => parse_deleted_coaches(raw),
        _ => Err(format!("Unknown table key: {key}")),
    }
}

fn write_csv_field<W: Write>(w: &mut W, s: &str) -> std::io::Result<()> {
    if s.contains([',', '"', '\n', '\r']) {
        w.write_all(b"\"")?;
        for b in s.as_bytes() {
            if *b == b'"' {
                w.write_all(b"\"\"")?;
            } else {
                w.write_all(&[*b])?;
            }
        }
        w.write_all(b"\"")
    } else {
        w.write_all(s.as_bytes())
    }
}

fn write_csv(table: &TableData, dest: &Path) -> Result<(), String> {
    if table.rows.is_empty() {
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = File::create(dest).map_err(|e| e.to_string())?;
    let mut w = BufWriter::new(file);
    w.write_all(b"\xEF\xBB\xBF").map_err(|e| e.to_string())?;
    for (i, col) in table.columns.iter().enumerate() {
        if i > 0 {
            w.write_all(b",").map_err(|e| e.to_string())?;
        }
        write_csv_field(&mut w, col).map_err(|e| e.to_string())?;
    }
    w.write_all(b"\r\n").map_err(|e| e.to_string())?;
    for row in &table.rows {
        for (i, cell) in row.iter().enumerate() {
            if i > 0 {
                w.write_all(b",").map_err(|e| e.to_string())?;
            }
            write_csv_field(&mut w, &cell.as_display()).map_err(|e| e.to_string())?;
        }
        w.write_all(b"\r\n").map_err(|e| e.to_string())?;
    }
    w.flush().map_err(|e| e.to_string())
}

fn write_json(table: &TableData, dest: &Path) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let arr: Vec<serde_json::Value> = table
        .rows
        .iter()
        .map(|row| {
            let mut map = serde_json::Map::with_capacity(table.columns.len());
            for (col, val) in table.columns.iter().zip(row.iter()) {
                map.insert((*col).to_string(), val.to_json_value());
            }
            serde_json::Value::Object(map)
        })
        .collect();
    let file = File::create(dest).map_err(|e| e.to_string())?;
    let mut w = BufWriter::new(file);
    serde_json::to_writer_pretty(&mut w, &arr).map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())
}

fn write_txt(table: &TableData, dest: &Path) -> Result<(), String> {
    if table.rows.is_empty() {
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut widths: Vec<usize> = table.columns.iter().map(|c| c.len()).collect();
    let display_rows: Vec<Vec<String>> = table
        .rows
        .iter()
        .map(|row| {
            row.iter()
                .enumerate()
                .map(|(i, v)| {
                    let s = v.as_display();
                    let char_len = s.chars().count();
                    if char_len > widths[i] {
                        widths[i] = char_len;
                    }
                    s
                })
                .collect()
        })
        .collect();

    let file = File::create(dest).map_err(|e| e.to_string())?;
    let mut w = BufWriter::new(file);
    let hdr_line = table
        .columns
        .iter()
        .enumerate()
        .map(|(i, h)| format!("{:<width$}", h, width = widths[i]))
        .collect::<Vec<_>>()
        .join("  ");
    writeln!(w, "{}", hdr_line.trim_end()).map_err(|e| e.to_string())?;
    let sep_line = widths
        .iter()
        .map(|&wd| "-".repeat(wd))
        .collect::<Vec<_>>()
        .join("  ");
    writeln!(w, "{sep_line}").map_err(|e| e.to_string())?;
    for row in display_rows {
        let line = row
            .iter()
            .enumerate()
            .map(|(i, val)| {
                let pad = widths[i].saturating_sub(val.chars().count());
                format!("{val}{}", " ".repeat(pad))
            })
            .collect::<Vec<_>>()
            .join("  ");
        writeln!(w, "{}", line.trim_end()).map_err(|e| e.to_string())?;
    }
    w.flush().map_err(|e| e.to_string())
}

pub fn resolve_table_bytes<'a>(
    decrypted_files: &'a HashMap<String, Vec<u8>>,
) -> HashMap<&'static str, &'a [u8]> {
    let specs = table_specs();
    let mut mapping: HashMap<&'static str, &'a [u8]> = HashMap::new();
    for spec in &specs {
        if let Some(data) = decrypted_files.get(&spec.hash) {
            mapping.insert(spec.key, data.as_slice());
        }
    }

    let detectors: [(&'static str, fn(&[u8]) -> bool); 7] = [
        ("players", looks_like_player_table),
        ("teams", looks_like_team_table),
        ("special_teams", looks_like_special_team_table),
        ("coaches", looks_like_coach_table),
        ("competitions", looks_like_competition_table),
        ("stadiums", looks_like_stadium_table),
        ("countries", looks_like_country_table),
    ];
    for (key, det) in detectors {
        if !mapping.contains_key(key) {
            for data in decrypted_files.values() {
                if det(data) {
                    mapping.insert(key, data.as_slice());
                    break;
                }
            }
        }
    }
    mapping
}

pub fn extract_database<F>(
    game_dir: &Path,
    output_dir: &Path,
    opts: &ExtractOptions,
    mut progress: F,
) -> Result<ExtractResult, String>
where
    F: FnMut(u8, &str),
{
    let selected_formats = [
        opts.export_csv,
        opts.export_json,
        opts.export_txt,
        opts.export_raw_bin,
    ]
    .into_iter()
    .filter(|&x| x)
    .count();
    if selected_formats == 0 {
        return Err("Please select at least one output format (CSV, JSON, TXT, or Raw .bin).".to_string());
    }
    let multi_format = selected_formats > 1;

    let selected_tables: HashSet<String> = match &opts.tables {
        Some(set) => set.clone(),
        None => ALL_TABLES.iter().map(|(k, _)| (*k).to_string()).collect(),
    };

    fs::create_dir_all(output_dir)
        .map_err(|e| format!("Failed to create {}: {e}", output_dir.display()))?;

    progress(5, "Checking eFootball installation folder...");
    let (exe_path, cpks) = validate_game_dir(game_dir)?;

    if opts.auto_load_keys {
        if let Some(exe) = exe_path {
            progress(12, "Reading encryption keys from eFootball.exe...");
            let _ = load_keys_from_exe(&exe);
        }
    }

    let specs = table_specs();
    let named_raw: HashMap<String, &'static str> =
        specs.iter().map(|s| (s.hash.clone(), s.raw_name)).collect();
    let extra_unhashed: HashMap<String, &'static str> = [
        "common/etc/pesdb/BallCondition.bin",
        "common/etc/pesdb/City.bin",
        "common/etc/pesdb/CoachBooster.bin",
        "common/etc/pesdb/CoachLink.bin",
        "common/etc/pesdb/CoachTactics.bin",
        "common/etc/pesdb/CoachTacticsFormation.bin",
        "common/etc/pesdb/Combination.bin",
        "common/etc/pesdb/CompetitionBerth.bin",
        "common/etc/pesdb/CompetitionSlots.bin",
        "common/etc/pesdb/CompetitionTournament.bin",
        "common/etc/pesdb/CompetitionTournamentAssignment.bin",
        "common/etc/pesdb/CompetitionTournamentDetail.bin",
        "common/etc/pesdb/CompetitionTournamentPosition.bin",
        "common/etc/pesdb/CompetitionTournamentPositionFor3Rd.bin",
        "common/etc/pesdb/GameDefine.bin",
        "common/etc/pesdb/PlayerBooster.bin",
        "common/etc/pesdb/PlayerSkill.bin",
        "common/etc/pesdb/PlayerVariationAdditionalInfo.bin",
        "common/etc/pesdb/PlayerVariationPrSkill.bin",
        "common/etc/pesdb/PlayerWeekly.bin",
        "common/etc/pesdb/Playstyle.bin",
        "common/etc/pesdb/SpecialPlayerAssignment.bin",
        "common/etc/pesdb/StadiumOrder.bin",
        "common/etc/pesdb/StadiumOrderInConfederation.bin",
        "common/etc/pesdb/StadiumWeight.bin",
        "common/etc/pesdb/Tactics.bin",
        "common/etc/pesdb/TacticsFormation.bin",
        "common/etc/pesdb/TeamColor.bin",
        "common/etc/pesdb/TeamWeekly.bin",
        "common/etc/pesdb/Weather.bin",
        "common/etc/appearance/BootsHighCut.bin",
        "common/etc/appearance/PlayerAppearance.bin",
        "common/etc/StadiumEditParam.bin",
        "common/etc/TeamColor.bin",
        "common/etc/data_st_list.bin",
        "common/etc/st_bill_config.xml",
    ]
    .into_iter()
    .map(|p| (pes_path_hash(p), p))
    .collect();
    let mut decrypted_files: HashMap<String, Vec<u8>> = HashMap::new();

    for (idx, cpk) in cpks.iter().enumerate() {
        let base_pct = 20 + ((idx * 45) / cpks.len().max(1)) as u8;
        let cpk_name = cpk
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "cpk".to_string());
        progress(base_pct, &format!("Reading {cpk_name}..."));

        for (rel_name, entry_bytes) in read_cpk_entries(cpk)? {
            let mut fname = Path::new(&rel_name)
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !named_raw.contains_key(&fname) && rel_name.replace('\\', "/").contains('/') {
                let h = pes_path_hash(&rel_name);
                if named_raw.contains_key(&h) {
                    fname = h;
                }
            }
            if !opts.include_all_raw_bins
                && !named_raw.contains_key(&fname)
                && entry_bytes.len() < 40_000
            {
                continue;
            }
            if is_container(&entry_bytes) {
                if let Ok((_, raw)) = unpack_container(&entry_bytes) {
                    decrypted_files.insert(fname, raw);
                }
            } else if entry_bytes.len() > 16 || !decrypted_files.contains_key(&fname) {
                decrypted_files.insert(fname, entry_bytes);
            }
        }
    }

    progress(70, "Parsing selected tables...");
    let table_bytes = resolve_table_bytes(&decrypted_files);
    let mut parsed_tables: Vec<(&'static str, TableData)> = Vec::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for &(key, _) in ALL_TABLES {
        if selected_tables.contains(key) {
            if let Some(&raw) = table_bytes.get(key) {
                let data = parse_table(key, raw, opts.include_japanese)?;
                counts.insert(key.to_string(), data.rows.len());
                parsed_tables.push((key, data));
            }
        }
    }

    let mut files_written = Vec::new();
    if opts.export_csv {
        progress(78, "Writing CSV files...");
        let dir = if multi_format {
            output_dir.join("csv")
        } else {
            output_dir.to_path_buf()
        };
        for (name, data) in &parsed_tables {
            if !data.rows.is_empty() {
                let dest = dir.join(format!("{name}.csv"));
                write_csv(data, &dest)?;
                files_written.push(dest);
            }
        }
    }
    if opts.export_json {
        progress(84, "Writing JSON files...");
        let dir = if multi_format {
            output_dir.join("json")
        } else {
            output_dir.to_path_buf()
        };
        for (name, data) in &parsed_tables {
            if !data.rows.is_empty() {
                let dest = dir.join(format!("{name}.json"));
                write_json(data, &dest)?;
                files_written.push(dest);
            }
        }
    }
    if opts.export_txt {
        progress(90, "Writing TXT files...");
        let dir = if multi_format {
            output_dir.join("txt")
        } else {
            output_dir.to_path_buf()
        };
        for (name, data) in &parsed_tables {
            if !data.rows.is_empty() {
                let dest = dir.join(format!("{name}.txt"));
                write_txt(data, &dest)?;
                files_written.push(dest);
            }
        }
    }
    if opts.export_raw_bin {
        progress(95, "Writing raw decrypted .bin files...");
        let raw_dir = if multi_format {
            output_dir.join("raw_bin")
        } else {
            output_dir.to_path_buf()
        };
        fs::create_dir_all(&raw_dir).map_err(|e| e.to_string())?;
        for (h, data) in &decrypted_files {
            if let Some(&friendly) = named_raw.get(h) {
                let dest = raw_dir.join(friendly);
                fs::write(&dest, data).map_err(|e| e.to_string())?;
                files_written.push(dest);
            } else if opts.include_all_raw_bins {
                let rel = extra_unhashed.get(h).copied().unwrap_or(h.as_str());
                let dest = raw_dir.join("all_unhashed").join(rel);
                if let Some(p) = dest.parent() {
                    fs::create_dir_all(p).map_err(|e| e.to_string())?;
                }
                fs::write(&dest, data).map_err(|e| e.to_string())?;
                files_written.push(dest);
            }
        }
    }

    progress(100, "Done!");
    Ok(ExtractResult {
        counts,
        decrypted_count: decrypted_files.len(),
        files_written,
        output_dir: output_dir.to_path_buf(),
    })
}
