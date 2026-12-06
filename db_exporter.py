"""High-level eFootball database extractor and multi-format exporter (CSV, JSON, TXT, Raw .bin)."""

from __future__ import annotations

import csv
import hashlib
import io
import json
import os
from pathlib import Path
import re
import struct
from typing import Callable
import winreg

from container import is_container, load_keys_from_exe, unpack_container
from cpk_reader import iter_cpk_entries

def _pes_path_hash(rel_path: str) -> str:
    return hashlib.sha256(rel_path.replace("\\", "/").upper().encode("ascii")).hexdigest()


# Exact CPK path hashes (SHA-256 of UPPERCASE relative path); core tables also keep structural fallback.
PLAYER_HASH = _pes_path_hash("common/etc/pesdb/Player.bin")
TEAM_HASH = _pes_path_hash("common/etc/pesdb/Team.bin")
SPECIAL_TEAM_HASH = _pes_path_hash("common/etc/pesdb/PlayerVariationDetail.bin")
ASSIGNMENT_HASH = _pes_path_hash("common/etc/pesdb/PlayerAssignment.bin")
COACH_HASH = _pes_path_hash("common/etc/pesdb/Coach.bin")
COMPETITION_HASH = _pes_path_hash("common/etc/pesdb/CompetitionUnit.bin")
STADIUM_HASH = _pes_path_hash("common/etc/pesdb/Stadium.bin")
COUNTRY_HASH = _pes_path_hash("common/etc/pesdb/Country.bin")
MODEL_HASH = "0a90845e166926abb3b340e412be40478ef9136e0571a7d5971aed2fcd6e90d7"

COACH_VARIATION_HASH = _pes_path_hash("common/etc/pesdb/CoachVariationDetail.bin")
DERBY_HASH = _pes_path_hash("common/etc/pesdb/Derby.bin")
COMPETITION_ENTRY_HASH = _pes_path_hash("common/etc/pesdb/CompetitionEntry.bin")
CATEGORY_TEAM_LIST_HASH = _pes_path_hash("common/etc/pesdb/CategoryTeamList.bin")
BOOTS_HASH = _pes_path_hash("common/etc/pesdb/Boots.bin")
BALL_HASH = _pes_path_hash("common/etc/pesdb/Ball.bin")
GLOVE_HASH = _pes_path_hash("common/etc/pesdb/Glove.bin")
PLAYER_BOOTS_HASH = _pes_path_hash("common/etc/appearance/BootsList.bin")
PLAYER_GLOVES_HASH = _pes_path_hash("common/etc/appearance/GloveList.bin")
PLAYERCARD_CONV_HASH = _pes_path_hash("common/etc/playercard/filenameConvTable.csv")
SPECIAL_ASSIGNMENT_KIND_HASH = _pes_path_hash("common/etc/pesdb/SpecialPlayerAssignmentKind.bin")
DELETED_PLAYERS_HASH = _pes_path_hash("common/etc/pesdb/PlayerDeleteList.bin")
DELETED_COACHES_HASH = _pes_path_hash("common/etc/pesdb/CoachDeleteList.bin")

NAMED_RAW_FILES: dict[str, str] = {
    PLAYER_HASH: "Player.bin",
    TEAM_HASH: "Team.bin",
    SPECIAL_TEAM_HASH: "SpecialTeams.bin",
    ASSIGNMENT_HASH: "PlayerAssignment.bin",
    COACH_HASH: "Coach.bin",
    COMPETITION_HASH: "Competition.bin",
    STADIUM_HASH: "Stadium.bin",
    COUNTRY_HASH: "Country.bin",
    MODEL_HASH: "PlayerModels.bin",
    COACH_VARIATION_HASH: "CoachVariationDetail.bin",
    DERBY_HASH: "Derby.bin",
    COMPETITION_ENTRY_HASH: "CompetitionEntry.bin",
    CATEGORY_TEAM_LIST_HASH: "CategoryTeamList.bin",
    BOOTS_HASH: "Boots.bin",
    BALL_HASH: "Ball.bin",
    GLOVE_HASH: "Glove.bin",
    PLAYER_BOOTS_HASH: "BootsList.bin",
    PLAYER_GLOVES_HASH: "GloveList.bin",
    PLAYERCARD_CONV_HASH: "filenameConvTable.csv",
    SPECIAL_ASSIGNMENT_KIND_HASH: "SpecialPlayerAssignmentKind.bin",
    DELETED_PLAYERS_HASH: "PlayerDeleteList.bin",
    DELETED_COACHES_HASH: "CoachDeleteList.bin",
}

ALL_TABLES: list[tuple[str, str]] = [
    ("players", "Players"),
    ("teams", "Teams"),
    ("special_teams", "Special Teams"),
    ("player_assignments", "Player Assignments"),
    ("coaches", "Coaches"),
    ("competitions", "Competitions"),
    ("stadiums", "Stadiums"),
    ("countries", "Countries"),
    ("player_models", "Face / Model IDs"),
    ("coach_variations", "Coach Variations"),
    ("derbies", "Derbies"),
    ("competition_entries", "Competition Entries"),
    ("category_team_lists", "Category Team Lists"),
    ("boots", "Boots"),
    ("balls", "Balls"),
    ("gloves", "Gloves"),
    ("player_boots", "Player Boots"),
    ("player_gloves", "Player Gloves"),
    ("playercard_conv", "Playercard Filenames"),
    ("special_assignment_kinds", "Assignment Kinds"),
    ("deleted_players", "Deleted Players"),
    ("deleted_coaches", "Deleted Coaches"),
]

DEFAULT_TABLES: tuple[str, ...] = (
    "players",
    "teams",
    "special_teams",
    "player_assignments",
    "coaches",
    "competitions",
    "stadiums",
    "countries",
    "player_models",
)

PLAYER_STRIDE = 392

POSITIONS = (
    "GK",
    "CB",
    "LB",
    "RB",
    "DMF",
    "CMF",
    "LMF",
    "RMF",
    "AMF",
    "LWF",
    "RWF",
    "SS",
    "CF",
)
TEAM_STRIDE = 1600
SPECIAL_TEAM_STRIDE = 168
ASSIGNMENT_STRIDE = 24
COACH_STRIDE = 176
COMPETITION_STRIDE = 2472
STADIUM_STRIDE = 1096
COUNTRY_STRIDE = 1488
MODEL_STRIDE = 16
COACH_VARIATION_STRIDE = 160
DERBY_STRIDE = 12
COMPETITION_ENTRY_STRIDE = 12
CATEGORY_TEAM_LIST_STRIDE = 12
BOOTS_STRIDE = 304
BALL_STRIDE = 188
GLOVE_STRIDE = 204
EQUIPMENT_LINK_STRIDE = 16
SPECIAL_ASSIGNMENT_KIND_STRIDE = 136
DELETE_LIST_STRIDE = 8

EFOOTBALL_STEAM_APP_ID = "1665460"
ProgressCallback = Callable[[int, str], None]


def get_default_output_dir() -> Path:
    """Return <User Documents>\\eFootball Database Decoder."""
    if os.name == "nt":
        try:
            with winreg.OpenKey(
                winreg.HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders",
            ) as key:
                raw_docs, _ = winreg.QueryValueEx(key, "Personal")
                docs = Path(os.path.expandvars(raw_docs))
                if docs.is_dir():
                    return docs / "eFootball Database Decoder"
        except OSError:
            pass
    return Path.home() / "Documents" / "eFootball Database Decoder"


def _is_valid_install_dir(path: Path) -> bool:
    cpk_dir = path / "cpk"
    return cpk_dir.is_dir() and any(cpk_dir.glob("dt200*.cpk"))


def _resolve_install_from_file_or_dir(target: Path) -> Path | None:
    cur = target if target.is_dir() else target.parent
    for _ in range(5):
        if _is_valid_install_dir(cur):
            return cur
        if cur.parent == cur:
            break
        cur = cur.parent
    return None


def _parse_lnk_paths(lnk_path: Path) -> list[Path]:
    try:
        data = lnk_path.read_bytes()
    except OSError:
        return []
    paths: list[Path] = []
    for pat in (
        rb"[A-Za-z]:\\[^\x00\r\n\"]{3,240}",
        rb"(?:[A-Za-z]\x00:\x00\\\x00)(?:[^\x00]\x00){3,240}",
    ):
        for m in re.finditer(pat, data):
            raw = m.group(0)
            try:
                text = (
                    raw.decode("utf-16le")
                    if b"\x00" in raw
                    else raw.decode("mbcs", errors="ignore")
                )
                paths.append(Path(text.strip()))
            except Exception:
                continue
    return paths


def _scan_desktop_shortcuts() -> list[Path]:
    candidates: list[Path] = []
    desktops = [Path.home() / "Desktop"]
    public_env = os.environ.get("PUBLIC")
    if public_env:
        desktops.append(Path(public_env) / "Desktop")

    for desktop in desktops:
        if not desktop.is_dir():
            continue
        for item in desktop.iterdir():
            if not item.is_file() or "efootball" not in item.name.lower():
                continue
            ext = item.suffix.lower()
            if ext == ".lnk":
                for p in _parse_lnk_paths(item):
                    resolved = _resolve_install_from_file_or_dir(p)
                    if resolved:
                        candidates.append(resolved)
            elif ext == ".url":
                try:
                    txt = item.read_text(encoding="utf-8", errors="ignore")
                except OSError:
                    continue
                for line in txt.splitlines():
                    if line.lower().startswith("iconfile="):
                        icon_path = Path(line.split("=", 1)[1].strip())
                        resolved = _resolve_install_from_file_or_dir(icon_path)
                        if resolved:
                            candidates.append(resolved)
    return candidates


def _scan_steam_registry_and_libraries() -> list[Path]:
    candidates: list[Path] = []
    if os.name != "nt":
        return candidates

    uninstall_keys = [
        (
            winreg.HKEY_LOCAL_MACHINE,
            rf"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App {EFOOTBALL_STEAM_APP_ID}",
        ),
        (
            winreg.HKEY_LOCAL_MACHINE,
            rf"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Steam App {EFOOTBALL_STEAM_APP_ID}",
        ),
    ]
    for root_key, subkey in uninstall_keys:
        try:
            with winreg.OpenKey(root_key, subkey) as k:
                loc, _ = winreg.QueryValueEx(k, "InstallLocation")
                candidates.append(Path(loc))
        except OSError:
            pass

    steam_roots: list[Path] = []
    for root_key, subkey, val_name in (
        (winreg.HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath"),
        (winreg.HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath"),
        (winreg.HKEY_LOCAL_MACHINE, r"SOFTWARE\Valve\Steam", "InstallPath"),
    ):
        try:
            with winreg.OpenKey(root_key, subkey) as k:
                val, _ = winreg.QueryValueEx(k, val_name)
                steam_roots.append(Path(val))
        except OSError:
            pass

    for steam_root in steam_roots:
        candidates.append(steam_root / "steamapps" / "common" / "eFootball")
        vdf = steam_root / "steamapps" / "libraryfolders.vdf"
        if vdf.is_file():
            try:
                content = vdf.read_text(encoding="utf-8", errors="ignore")
                for m in re.finditer(r'"path"\s+"([^"]+)"', content):
                    lib = Path(m.group(1).replace("\\\\", "\\"))
                    candidates.append(lib / "steamapps" / "common" / "eFootball")
            except OSError:
                pass

    return candidates


def find_efootball_install() -> Path | None:
    """Find eFootball install via Desktop shortcuts, Steam registry/libraries, and common paths."""
    candidates: list[Path] = []
    candidates.extend(_scan_desktop_shortcuts())
    candidates.extend(_scan_steam_registry_and_libraries())

    for letter in "CDEFGHIJKLMNOPQRSTUVWXYZ":
        drive = Path(f"{letter}:/")
        if not drive.exists():
            continue
        candidates.extend(
            [
                drive / "SteamLibrary" / "steamapps" / "common" / "eFootball",
                drive / "Program Files (x86)" / "Steam" / "steamapps" / "common" / "eFootball",
                drive / "Program Files" / "Steam" / "steamapps" / "common" / "eFootball",
                drive / "Steam" / "steamapps" / "common" / "eFootball",
                drive / "Games" / "eFootball",
            ]
        )

    seen: set[Path] = set()
    for path in candidates:
        try:
            resolved = path.resolve()
        except OSError:
            continue
        if resolved in seen:
            continue
        seen.add(resolved)
        if _is_valid_install_dir(resolved):
            return resolved
    return None


def validate_game_dir(game_dir: Path) -> tuple[Path | None, list[Path]]:
    """Return (exe_path_or_none, ordered_cpk_paths) for an eFootball install folder."""
    cpk_dir = game_dir / "cpk"
    if not cpk_dir.is_dir():
        raise FileNotFoundError(
            f"Could not find a 'cpk' folder inside:\n{game_dir}\n\n"
            "Select the main eFootball folder that contains 'cpk' and 'eFootball'."
        )

    base_cpks = sorted(cpk_dir.glob("dt200*.cpk"))
    patch_cpks = sorted(cpk_dir.glob("dt8*.cpk"))
    cpks = base_cpks + patch_cpks
    if not cpks:
        raise FileNotFoundError(f"No database CPK files (dt200*.cpk / dt8*.cpk) found in {cpk_dir}.")

    exe_path = game_dir / "eFootball" / "Binaries" / "Win64" / "eFootball.exe"
    return (exe_path if exe_path.exists() else None), cpks


def _read_bits(buf: bytes, bit_offset: int, width: int) -> int:
    val = 0
    for i in range(width):
        b = bit_offset + i
        if (buf[b // 8] >> (b % 8)) & 1:
            val |= 1 << i
    return val


def _read_cstr(buf: bytes, offset: int, max_len: int) -> str:
    chunk = buf[offset : offset + max_len]
    nul = chunk.find(b"\x00")
    if nul != -1:
        chunk = chunk[:nul]
    return chunk.decode("utf-8", errors="replace").strip()


# ----------------------------------------------------------------------
# Structural fallback detectors (if Konami changes file hashes in updates)
# ----------------------------------------------------------------------
def _looks_like_player_table(raw: bytes) -> bool:
    if len(raw) < PLAYER_STRIDE * 100 or len(raw) % PLAYER_STRIDE != 0:
        return False
    rec0 = raw[:PLAYER_STRIDE]
    name = _read_cstr(rec0, 0x148, 0x40)
    shirt = _read_cstr(rec0, 0x91, 0x2F)
    return bool(name and shirt and all(32 <= ord(c) < 127 for c in shirt))


def _looks_like_team_table(raw: bytes) -> bool:
    if len(raw) < TEAM_STRIDE * 50 or len(raw) % TEAM_STRIDE != 0:
        return False
    id0 = struct.unpack_from("<I", raw, 0x0C)[0]
    id1 = struct.unpack_from("<I", raw, TEAM_STRIDE + 0x0C)[0]
    name0 = _read_cstr(raw, 0x18C, 0x46)
    return id0 == 1 and id1 == 2 and len(name0) >= 3


def _looks_like_special_team_table(raw: bytes) -> bool:
    if len(raw) < SPECIAL_TEAM_STRIDE * 100 or len(raw) % SPECIAL_TEAM_STRIDE != 0:
        return False
    id0, base0 = struct.unpack_from("<II", raw, 0x00)
    id1, _ = struct.unpack_from("<II", raw, SPECIAL_TEAM_STRIDE)
    name0 = _read_cstr(raw, 0x0C, 0x9C)
    return id1 == id0 + 1 and base0 > 0 and len(name0) >= 3 and all(32 <= ord(c) < 127 for c in name0[:8])


def _looks_like_coach_table(raw: bytes) -> bool:
    if len(raw) < COACH_STRIDE * 20 or len(raw) % COACH_STRIDE != 0:
        return False
    name0 = _read_cstr(raw, 0x7C, 0x34)
    return len(name0) >= 4 and all(32 <= ord(c) < 127 for c in name0)


def _looks_like_stadium_table(raw: bytes) -> bool:
    if len(raw) < STADIUM_STRIDE * 5 or len(raw) % STADIUM_STRIDE != 0:
        return False
    name0 = _read_cstr(raw, 0x2DC, 0x60)
    return len(name0) >= 4 and all(32 <= ord(c) < 127 for c in name0)


def _looks_like_competition_table(raw: bytes) -> bool:
    if len(raw) < COMPETITION_STRIDE * 5 or len(raw) % COMPETITION_STRIDE != 0:
        return False
    id0 = struct.unpack_from("<H", raw, 0x0A)[0]
    id1 = struct.unpack_from("<H", raw, COMPETITION_STRIDE + 0x0A)[0]
    name0 = _read_cstr(raw, 0x6F5, 0x60)
    return id0 == 1 and id1 == 2 and len(name0) >= 4


def _looks_like_country_table(raw: bytes) -> bool:
    if len(raw) < COUNTRY_STRIDE * 50 or len(raw) % COUNTRY_STRIDE != 0:
        return False
    name0 = _read_cstr(raw, 0x120, 0x40)
    return name0 == "Afghanistan" or (len(name0) >= 4 and all(32 <= ord(c) < 127 for c in name0))


# ----------------------------------------------------------------------
# Parsers
# ----------------------------------------------------------------------
def parse_players(raw: bytes, *, include_japanese: bool = False) -> list[dict]:
    if len(raw) % PLAYER_STRIDE != 0:
        raise ValueError(f"Unexpected Player.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // PLAYER_STRIDE):
        rec = raw[i * PLAYER_STRIDE : (i + 1) * PLAYER_STRIDE]
        player_id = struct.unpack_from("<I", rec, 0x08)[0]
        pos_idx = _read_bits(rec, 548, 4)
        row = {
            "player_id": player_id,
            "commentary_tag": f"R{player_id:06d}",
            "name": _read_cstr(rec, 0x148, 0x40),
            "shirt_name": _read_cstr(rec, 0x91, 0x2F),
            "position": POSITIONS[pos_idx] if pos_idx < len(POSITIONS) else str(pos_idx),
            "height_cm": _read_bits(rec, 248, 8) + 100,
            "weight_kg": _read_bits(rec, 280, 7) + 30,
        }
        if include_japanese:
            row["japanese_name"] = _read_cstr(rec, 0x54, 0x3D)
        rows.append(row)
    return rows


def parse_teams(raw: bytes, *, include_japanese: bool = False) -> list[dict]:
    if len(raw) % TEAM_STRIDE != 0:
        raise ValueError(f"Unexpected Team.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // TEAM_STRIDE):
        rec = raw[i * TEAM_STRIDE : (i + 1) * TEAM_STRIDE]
        team_id = struct.unpack_from("<I", rec, 0x0C)[0]
        row = {
            "team_id": team_id,
            "commentary_tag": f"F{team_id:04d}",
            "name_en": _read_cstr(rec, 0x18C, 0x46),
            "abbr": _read_cstr(rec, 0x376, 0x10),
        }
        if include_japanese:
            row["name_jp"] = _read_cstr(rec, 0x74, 0x46)
        rows.append(row)
    return rows


def parse_special_teams(raw: bytes) -> list[dict]:
    if len(raw) % SPECIAL_TEAM_STRIDE != 0:
        raise ValueError(f"Unexpected SpecialTeams.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // SPECIAL_TEAM_STRIDE):
        rec = raw[i * SPECIAL_TEAM_STRIDE : (i + 1) * SPECIAL_TEAM_STRIDE]
        entry_id, base_team_id = struct.unpack_from("<II", rec, 0x00)
        rows.append(
            {
                "entry_id": entry_id,
                "base_team_id": base_team_id,
                "name": _read_cstr(rec, 0x0C, 0x9C),
            }
        )
    return rows


def parse_player_assignments(raw: bytes) -> list[dict]:
    if len(raw) % ASSIGNMENT_STRIDE != 0:
        raise ValueError(f"Unexpected PlayerAssignment.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // ASSIGNMENT_STRIDE):
        rec = raw[i * ASSIGNMENT_STRIDE : (i + 1) * ASSIGNMENT_STRIDE]
        entry_id = struct.unpack_from("<I", rec, 0x00)[0]
        team_id = struct.unpack_from("<I", rec, 0x08)[0]
        player_id = struct.unpack_from("<I", rec, 0x0C)[0]
        shirt_number = rec[0x10] + 1
        order_index = rec[0x11] >> 2
        role_mask = rec[0x12]
        rows.append(
            {
                "entry_id": entry_id,
                "team_id": team_id,
                "player_id": player_id,
                "shirt_number": shirt_number,
                "order_index": order_index,
                "role_mask": role_mask,
                "is_captain": bool((role_mask >> 5) & 1),
                "is_penalty_taker": bool((role_mask >> 4) & 1),
            }
        )
    return rows


def parse_coaches(raw: bytes, *, include_japanese: bool = False) -> list[dict]:
    if len(raw) % COACH_STRIDE != 0:
        raise ValueError(f"Unexpected Coach.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // COACH_STRIDE):
        rec = raw[i * COACH_STRIDE : (i + 1) * COACH_STRIDE]
        coach_id = struct.unpack_from("<I", rec, 0x00)[0]
        row = {
            "coach_id": coach_id,
            "name": _read_cstr(rec, 0x7C, 0x34),
        }
        if include_japanese:
            row["japanese_name"] = _read_cstr(rec, 0x20, 0x2E)
        rows.append(row)
    return rows


def parse_competitions(raw: bytes) -> list[dict]:
    if len(raw) % COMPETITION_STRIDE != 0:
        raise ValueError(f"Unexpected Competition.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // COMPETITION_STRIDE):
        rec = raw[i * COMPETITION_STRIDE : (i + 1) * COMPETITION_STRIDE]
        comp_id = struct.unpack_from("<H", rec, 0x0A)[0]
        rows.append(
            {
                "competition_id": comp_id,
                "name_en": _read_cstr(rec, 0x6F5, 0x70),
            }
        )
    return rows


def parse_stadiums(raw: bytes) -> list[dict]:
    if len(raw) % STADIUM_STRIDE != 0:
        raise ValueError(f"Unexpected Stadium.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // STADIUM_STRIDE):
        rec = raw[i * STADIUM_STRIDE : (i + 1) * STADIUM_STRIDE]
        stadium_id = struct.unpack_from("<H", rec, 0x04)[0]
        rows.append(
            {
                "stadium_id": stadium_id,
                "name_en": _read_cstr(rec, 0x2DC, 0x80),
            }
        )
    return rows


def parse_countries(raw: bytes, *, include_japanese: bool = False) -> list[dict]:
    if len(raw) % COUNTRY_STRIDE != 0:
        raise ValueError(f"Unexpected Country.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // COUNTRY_STRIDE):
        rec = raw[i * COUNTRY_STRIDE : (i + 1) * COUNTRY_STRIDE]
        country_id = struct.unpack_from("<H", rec, 0x00)[0] & 0x3FF
        row = {
            "country_id": country_id,
            "name_en": _read_cstr(rec, 0x120, 0x50),
        }
        if include_japanese:
            row["name_jp"] = _read_cstr(rec, 0x4E, 0x42)
        rows.append(row)
    return rows


def parse_player_models(raw: bytes) -> list[dict]:
    if len(raw) % MODEL_STRIDE != 0:
        raise ValueError(f"Unexpected PlayerModels.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // MODEL_STRIDE):
        rec = raw[i * MODEL_STRIDE : (i + 1) * MODEL_STRIDE]
        player_id = struct.unpack_from("<I", rec, 0x00)[0]
        model_id = struct.unpack_from("<I", rec, 0x08)[0]
        rows.append(
            {
                "player_id": player_id,
                "model_id": model_id,
            }
        )
    return rows


def parse_coach_variations(raw: bytes) -> list[dict]:
    if len(raw) % COACH_VARIATION_STRIDE != 0:
        raise ValueError(f"Unexpected CoachVariationDetail.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // COACH_VARIATION_STRIDE):
        rec = raw[i * COACH_VARIATION_STRIDE : (i + 1) * COACH_VARIATION_STRIDE]
        coach_id = struct.unpack_from("<I", rec, 0x00)[0]
        rows.append(
            {
                "coach_id": coach_id,
                "name": _read_cstr(rec, 0x08, COACH_VARIATION_STRIDE - 0x08),
            }
        )
    return rows


def parse_derbies(raw: bytes) -> list[dict]:
    if len(raw) % DERBY_STRIDE != 0:
        raise ValueError(f"Unexpected Derby.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // DERBY_STRIDE):
        team_id_1, team_id_2, derby_id, _ = struct.unpack_from("<IIHH", raw, i * DERBY_STRIDE)
        rows.append(
            {
                "derby_id": derby_id,
                "team_id_1": team_id_1,
                "team_id_2": team_id_2,
            }
        )
    return rows


def parse_competition_entries(raw: bytes) -> list[dict]:
    if len(raw) % COMPETITION_ENTRY_STRIDE != 0:
        raise ValueError(f"Unexpected CompetitionEntry.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // COMPETITION_ENTRY_STRIDE):
        team_id, entry_id, comp_id, _ = struct.unpack_from("<IHHI", raw, i * COMPETITION_ENTRY_STRIDE)
        rows.append(
            {
                "entry_id": entry_id,
                "competition_id": comp_id,
                "team_id": team_id,
            }
        )
    return rows


def parse_category_team_lists(raw: bytes) -> list[dict]:
    if len(raw) % CATEGORY_TEAM_LIST_STRIDE != 0:
        raise ValueError(f"Unexpected CategoryTeamList.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // CATEGORY_TEAM_LIST_STRIDE):
        team_id, category_id, order_index = struct.unpack_from(
            "<III", raw, i * CATEGORY_TEAM_LIST_STRIDE
        )
        rows.append(
            {
                "category_id": category_id,
                "team_id": team_id,
                "order_index": order_index,
            }
        )
    return rows


def parse_boots(raw: bytes) -> list[dict]:
    if len(raw) % BOOTS_STRIDE != 0:
        raise ValueError(f"Unexpected Boots.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // BOOTS_STRIDE):
        rec = raw[i * BOOTS_STRIDE : (i + 1) * BOOTS_STRIDE]
        boots_id, brand_id = struct.unpack_from("<HH", rec, 0x00)
        rows.append(
            {
                "boots_id": boots_id,
                "brand_id": brand_id,
                "name": _read_cstr(rec, 204, 100),
                "material": _read_cstr(rec, 104, 100),
                "color": _read_cstr(rec, 4, 100),
            }
        )
    return rows


def parse_balls(raw: bytes) -> list[dict]:
    if len(raw) % BALL_STRIDE != 0:
        raise ValueError(f"Unexpected Ball.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // BALL_STRIDE):
        rec = raw[i * BALL_STRIDE : (i + 1) * BALL_STRIDE]
        ball_id, order_index = struct.unpack_from("<HH", rec, 0x00)
        rows.append(
            {
                "ball_id": ball_id,
                "order_index": order_index,
                "name": _read_cstr(rec, 4, BALL_STRIDE - 4),
            }
        )
    return rows


def parse_gloves(raw: bytes) -> list[dict]:
    if len(raw) % GLOVE_STRIDE != 0:
        raise ValueError(f"Unexpected Glove.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // GLOVE_STRIDE):
        rec = raw[i * GLOVE_STRIDE : (i + 1) * GLOVE_STRIDE]
        glove_id, brand_id = struct.unpack_from("<HH", rec, 0x00)
        rows.append(
            {
                "glove_id": glove_id,
                "brand_id": brand_id,
                "name": _read_cstr(rec, 104, 100),
                "color": _read_cstr(rec, 4, 100),
            }
        )
    return rows


def parse_player_boots(raw: bytes) -> list[dict]:
    if len(raw) % EQUIPMENT_LINK_STRIDE != 0:
        raise ValueError(f"Unexpected BootsList.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // EQUIPMENT_LINK_STRIDE):
        player_id, _, boots_id, _ = struct.unpack_from("<IIII", raw, i * EQUIPMENT_LINK_STRIDE)
        rows.append({"player_id": player_id, "boots_id": boots_id})
    return rows


def parse_player_gloves(raw: bytes) -> list[dict]:
    if len(raw) % EQUIPMENT_LINK_STRIDE != 0:
        raise ValueError(f"Unexpected GloveList.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // EQUIPMENT_LINK_STRIDE):
        player_id, _, glove_id, _ = struct.unpack_from("<IIII", raw, i * EQUIPMENT_LINK_STRIDE)
        rows.append({"player_id": player_id, "glove_id": glove_id})
    return rows


def parse_playercard_conv(raw: bytes) -> list[dict]:
    text = raw.decode("utf-8-sig", errors="replace")
    reader = csv.DictReader(io.StringIO(text))
    rows: list[dict] = []
    for rec in reader:
        before = (rec.get("before") or "").strip()
        after = (rec.get("after") or "").strip()
        if before or after:
            rows.append({"before": before, "after": after})
    return rows


def parse_special_assignment_kinds(raw: bytes) -> list[dict]:
    if len(raw) % SPECIAL_ASSIGNMENT_KIND_STRIDE != 0:
        raise ValueError(f"Unexpected SpecialPlayerAssignmentKind.bin size: {len(raw)}")
    rows: list[dict] = []
    for i in range(len(raw) // SPECIAL_ASSIGNMENT_KIND_STRIDE):
        rec = raw[i * SPECIAL_ASSIGNMENT_KIND_STRIDE : (i + 1) * SPECIAL_ASSIGNMENT_KIND_STRIDE]
        kind_id = struct.unpack_from("<I", rec, 0x00)[0]
        rows.append(
            {
                "kind_id": kind_id,
                "name": _read_cstr(rec, 0x04, SPECIAL_ASSIGNMENT_KIND_STRIDE - 0x04),
            }
        )
    return rows


def parse_deleted_players(raw: bytes) -> list[dict]:
    if len(raw) % DELETE_LIST_STRIDE != 0:
        raise ValueError(f"Unexpected PlayerDeleteList.bin size: {len(raw)}")
    return [
        {"player_id": struct.unpack_from("<I", raw, i * DELETE_LIST_STRIDE)[0]}
        for i in range(len(raw) // DELETE_LIST_STRIDE)
    ]


def parse_deleted_coaches(raw: bytes) -> list[dict]:
    if len(raw) % DELETE_LIST_STRIDE != 0:
        raise ValueError(f"Unexpected CoachDeleteList.bin size: {len(raw)}")
    return [
        {"coach_id": struct.unpack_from("<I", raw, i * DELETE_LIST_STRIDE)[0]}
        for i in range(len(raw) // DELETE_LIST_STRIDE)
    ]


def _write_csv(rows: list[dict], dest: Path) -> None:
    if not rows:
        return
    dest.parent.mkdir(parents=True, exist_ok=True)
    fieldnames = list(rows[0].keys())
    with dest.open("w", newline="", encoding="utf-8-sig") as f:
        writer = csv.DictWriter(f, fieldnames=fieldnames)
        writer.writeheader()
        writer.writerows(rows)


def _write_json(rows: list[dict], dest: Path) -> None:
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_text(json.dumps(rows, ensure_ascii=False, indent=2), encoding="utf-8")


def _write_txt(rows: list[dict], dest: Path) -> None:
    if not rows:
        return
    dest.parent.mkdir(parents=True, exist_ok=True)
    headers = list(rows[0].keys())
    widths = {h: max(len(h), *(len(str(r.get(h, ""))) for r in rows)) for h in headers}
    lines = ["  ".join(h.ljust(widths[h]) for h in headers)]
    lines.append("  ".join("-" * widths[h] for h in headers))
    for r in rows:
        lines.append("  ".join(str(r.get(h, "")).ljust(widths[h]) for h in headers).rstrip())
    dest.write_text("\n".join(lines) + "\n", encoding="utf-8")


def _resolve_table_bytes(decrypted_files: dict[str, bytes]) -> dict[str, bytes]:
    """Resolve known table keys using hash hints with structural fallback."""
    mapping: dict[str, bytes] = {}
    hint_map = {
        "players": PLAYER_HASH,
        "teams": TEAM_HASH,
        "special_teams": SPECIAL_TEAM_HASH,
        "player_assignments": ASSIGNMENT_HASH,
        "coaches": COACH_HASH,
        "competitions": COMPETITION_HASH,
        "stadiums": STADIUM_HASH,
        "countries": COUNTRY_HASH,
        "player_models": MODEL_HASH,
        "coach_variations": COACH_VARIATION_HASH,
        "derbies": DERBY_HASH,
        "competition_entries": COMPETITION_ENTRY_HASH,
        "category_team_lists": CATEGORY_TEAM_LIST_HASH,
        "boots": BOOTS_HASH,
        "balls": BALL_HASH,
        "gloves": GLOVE_HASH,
        "player_boots": PLAYER_BOOTS_HASH,
        "player_gloves": PLAYER_GLOVES_HASH,
        "playercard_conv": PLAYERCARD_CONV_HASH,
        "special_assignment_kinds": SPECIAL_ASSIGNMENT_KIND_HASH,
        "deleted_players": DELETED_PLAYERS_HASH,
        "deleted_coaches": DELETED_COACHES_HASH,
    }
    for key, h in hint_map.items():
        if h in decrypted_files:
            mapping[key] = decrypted_files[h]

    detectors = {
        "players": _looks_like_player_table,
        "teams": _looks_like_team_table,
        "special_teams": _looks_like_special_team_table,
        "coaches": _looks_like_coach_table,
        "competitions": _looks_like_competition_table,
        "stadiums": _looks_like_stadium_table,
        "countries": _looks_like_country_table,
    }
    for key, detector in detectors.items():
        if key not in mapping:
            for data in decrypted_files.values():
                if detector(data):
                    mapping[key] = data
                    break

    return mapping


def extract_database(
    game_dir: str | Path,
    output_dir: str | Path,
    *,
    export_csv: bool = True,
    export_json: bool = False,
    export_txt: bool = False,
    export_raw_bin: bool = False,
    tables: set[str] | tuple[str, ...] | list[str] | None = None,
    include_japanese: bool = False,
    include_all_raw_bins: bool = False,
    auto_load_keys: bool = True,
    progress: ProgressCallback | None = None,
) -> dict:
    """One-click extraction of eFootball's database directly from the game install folder."""
    selected_count = sum(bool(x) for x in (export_csv, export_json, export_txt, export_raw_bin))
    if selected_count == 0:
        raise ValueError("Please select at least one output format (CSV, JSON, TXT, or Raw .bin).")
    multi_format = selected_count > 1

    selected_tables = set(tables) if tables is not None else {k for k, _ in ALL_TABLES}

    def report(pct: int, msg: str) -> None:
        if progress is not None:
            progress(pct, msg)

    game_path = Path(game_dir)
    out_path = Path(output_dir)
    out_path.mkdir(parents=True, exist_ok=True)

    report(5, "Checking eFootball installation folder...")
    exe_path, cpks = validate_game_dir(game_path)

    if auto_load_keys and exe_path is not None:
        report(12, "Reading encryption keys from eFootball.exe...")
        try:
            load_keys_from_exe(exe_path)
        except Exception:
            pass

    known_hashes = set(NAMED_RAW_FILES.keys())
    decrypted_files: dict[str, bytes] = {}

    for idx, cpk in enumerate(cpks):
        base_pct = 20 + int((idx / max(1, len(cpks))) * 45)
        report(base_pct, f"Reading {cpk.name}...")
        for rel_name, entry_bytes in iter_cpk_entries(cpk):
            fname = Path(rel_name).name.lower()
            if fname not in known_hashes and "/" in rel_name.replace("\\", "/"):
                hashed = _pes_path_hash(rel_name)
                if hashed in known_hashes:
                    fname = hashed
            if not include_all_raw_bins and fname not in known_hashes and len(entry_bytes) < 40_000:
                continue
            if is_container(entry_bytes):
                _, raw = unpack_container(entry_bytes)
                decrypted_files[fname] = raw
            elif len(entry_bytes) > 16 or fname not in decrypted_files:
                decrypted_files[fname] = entry_bytes

    report(70, "Parsing selected tables...")
    table_bytes = _resolve_table_bytes(decrypted_files)

    parsers: dict[str, Callable[[bytes], list[dict]]] = {
        "players": lambda b: parse_players(b, include_japanese=include_japanese),
        "teams": lambda b: parse_teams(b, include_japanese=include_japanese),
        "special_teams": parse_special_teams,
        "player_assignments": parse_player_assignments,
        "coaches": lambda b: parse_coaches(b, include_japanese=include_japanese),
        "competitions": parse_competitions,
        "stadiums": parse_stadiums,
        "countries": lambda b: parse_countries(b, include_japanese=include_japanese),
        "player_models": parse_player_models,
        "coach_variations": parse_coach_variations,
        "derbies": parse_derbies,
        "competition_entries": parse_competition_entries,
        "category_team_lists": parse_category_team_lists,
        "boots": parse_boots,
        "balls": parse_balls,
        "gloves": parse_gloves,
        "player_boots": parse_player_boots,
        "player_gloves": parse_player_gloves,
        "playercard_conv": parse_playercard_conv,
        "special_assignment_kinds": parse_special_assignment_kinds,
        "deleted_players": parse_deleted_players,
        "deleted_coaches": parse_deleted_coaches,
    }

    parsed_tables: dict[str, list[dict]] = {}
    for key, _ in ALL_TABLES:
        if key in selected_tables and key in table_bytes:
            parsed_tables[key] = parsers[key](table_bytes[key])

    written: list[Path] = []
    format_writers = [
        (export_csv, "csv", ".csv", _write_csv, 78),
        (export_json, "json", ".json", _write_json, 84),
        (export_txt, "txt", ".txt", _write_txt, 90),
    ]
    for enabled, sub_dir, ext, writer_fn, pct in format_writers:
        if not enabled:
            continue
        report(pct, f"Writing {sub_dir.upper()} files...")
        target_dir = out_path / sub_dir if multi_format else out_path
        for name, rows in parsed_tables.items():
            if rows:
                dest = target_dir / f"{name}{ext}"
                writer_fn(rows, dest)
                written.append(dest)

    if export_raw_bin:
        report(95, "Writing raw decrypted .bin files...")
        raw_dir = out_path / "raw_bin" if multi_format else out_path
        raw_dir.mkdir(parents=True, exist_ok=True)
        for h, data in decrypted_files.items():
            friendly = NAMED_RAW_FILES.get(h)
            if friendly:
                dest = raw_dir / friendly
                dest.write_bytes(data)
                written.append(dest)
            elif include_all_raw_bins:
                dest = raw_dir / "all_hashed" / h
                dest.parent.mkdir(parents=True, exist_ok=True)
                dest.write_bytes(data)
                written.append(dest)

    report(100, "Done!")
    counts = {k: len(v) for k, v in parsed_tables.items()}
    return {
        "players": counts.get("players", 0),
        "teams": counts.get("teams", 0),
        "special_teams": counts.get("special_teams", 0),
        "counts": counts,
        "decrypted_count": len(decrypted_files),
        "files_written": [str(p) for p in written],
        "output_dir": str(out_path),
    }
