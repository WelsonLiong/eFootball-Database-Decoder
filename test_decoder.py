"""Unit and integration tests for eFootball Database Decoder."""

from __future__ import annotations

import csv
import json
from pathlib import Path
import tempfile
import tkinter as tk
import unittest

import zlib

from container import (
    HEADER_STRUCT,
    KEY_VARIANTS,
    extract_keys_from_exe,
    unpack_container,
    xorshift128_xor,
)
from db_exporter import (
    PLAYER_HASH,
    SPECIAL_TEAM_HASH,
    TEAM_HASH,
    _resolve_table_bytes,
    extract_database,
    find_efootball_install,
    get_default_output_dir,
)
from eFootballDatabaseDecoder_gui import EFootballDatabaseDecoderApp
from version import __version__

EFOOTBALL_DIR = Path(r"E:\SteamLibrary\steamapps\common\eFootball")
EFOOTBALL_EXE = EFOOTBALL_DIR / "eFootball" / "Binaries" / "Win64" / "eFootball.exe"


class DecoderTests(unittest.TestCase):
    def test_container_unpack_all_variants_and_alignments(self) -> None:
        samples = [
            b"A" * 16,
            b"B" * 17,
            b"C" * 18,
            b"D" * 19,
            b"Player.bin test payload 0123456789" * 100 + b"XYZ",
        ]
        for variant in (0, 1, 2):
            flag1 = 0x20 | variant
            for flag2 in (0x01, 0x02, 0x83, 0xD3):
                for sample in samples:
                    payload = zlib.compress(sample) if (flag2 & 1) else sample
                    if (flag2 >> 1) & 1:
                        payload = xorshift128_xor(
                            payload, len(payload), len(sample), KEY_VARIANTS[variant]
                        )
                    blob = (
                        HEADER_STRUCT.pack(0xFF, flag1, flag2, b"WESYS", len(payload), len(sample))
                        + payload
                    )
                    hdr, unpacked = unpack_container(blob)
                    self.assertEqual(hdr.variant, variant)
                    self.assertEqual(hdr.flag2, flag2)
                    self.assertEqual(unpacked, sample)

    def test_extract_keys_from_exe(self) -> None:
        if not EFOOTBALL_EXE.exists():
            self.skipTest("eFootball.exe not found")
        info = extract_keys_from_exe(EFOOTBALL_EXE)
        self.assertEqual(info["variants_int"], KEY_VARIANTS)

    def test_auto_detect_and_full_multiformat_export(self) -> None:
        if not EFOOTBALL_DIR.exists():
            self.skipTest("eFootball install not found")
        detected = find_efootball_install()
        self.assertIsNotNone(detected)

        with tempfile.TemporaryDirectory() as tmp:
            out_dir = Path(tmp) / "export"
            # Default export (Japanese names OFF, all 11 tables)
            res = extract_database(
                EFOOTBALL_DIR,
                out_dir,
                export_csv=True,
                export_json=True,
                export_txt=True,
                export_raw_bin=True,
                include_japanese=False,
                include_all_raw_bins=False,
            )
            self.assertGreater(res["players"], 30000)
            self.assertGreater(res["teams"], 900)
            self.assertGreater(res["special_teams"], 10000)
            for tbl in (
                "player_assignments",
                "coaches",
                "competitions",
                "stadiums",
                "countries",
                "player_models",
                "coach_variations",
                "derbies",
                "competition_entries",
                "category_team_lists",
                "boots",
                "balls",
                "gloves",
                "player_boots",
                "player_gloves",
                "playercard_conv",
                "special_assignment_kinds",
                "deleted_players",
                "deleted_coaches",
            ):
                self.assertGreater(res["counts"][tbl], 0, f"Missing rows for {tbl}")
                self.assertTrue((out_dir / "csv" / f"{tbl}.csv").exists())
                self.assertTrue((out_dir / "json" / f"{tbl}.json").exists())
                self.assertTrue((out_dir / "txt" / f"{tbl}.txt").exists())

            # Verify CSV omits Japanese names by default
            with (out_dir / "csv" / "players.csv").open("r", encoding="utf-8-sig") as f:
                rows = list(csv.DictReader(f))
            self.assertEqual(len(rows), res["players"])
            self.assertIn("player_id", rows[0])
            self.assertIn("position", rows[0])
            self.assertIn("height_cm", rows[0])
            self.assertIn("weight_kg", rows[0])
            self.assertNotIn("japanese_name", rows[0])

            # Verify JSON omits Japanese names by default
            teams_json = json.loads((out_dir / "json" / "teams.json").read_text(encoding="utf-8"))
            self.assertEqual(len(teams_json), res["teams"])
            self.assertIn("team_id", teams_json[0])
            self.assertNotIn("name_jp", teams_json[0])

            # Verify TXT
            teams_txt = (out_dir / "txt" / "teams.txt").read_text(encoding="utf-8").splitlines()
            self.assertEqual(len(teams_txt), res["teams"] + 2)
            self.assertIn("team_id", teams_txt[0])
            self.assertNotIn("name_jp", teams_txt[0])
            self.assertTrue((out_dir / "txt" / "players.txt").exists())

            # Verify named raw .bin files
            self.assertTrue((out_dir / "raw_bin" / "Player.bin").exists())
            self.assertTrue((out_dir / "raw_bin" / "Team.bin").exists())
            self.assertTrue((out_dir / "raw_bin" / "SpecialTeams.bin").exists())

            # Verify include_japanese=True includes Japanese name columns
            jp_dir = Path(tmp) / "export_jp"
            extract_database(
                EFOOTBALL_DIR,
                jp_dir,
                export_csv=True,
                include_japanese=True,
            )
            with (jp_dir / "players.csv").open("r", encoding="utf-8-sig") as f:
                jp_rows = list(csv.DictReader(f))
            self.assertIn("japanese_name", jp_rows[0])

    def test_structural_fallback_when_hashes_change(self) -> None:
        if not EFOOTBALL_DIR.exists():
            self.skipTest("eFootball install not found")
        with tempfile.TemporaryDirectory() as tmp:
            out_dir = Path(tmp) / "bins"
            extract_database(EFOOTBALL_DIR, out_dir, export_csv=False, export_raw_bin=True)
            renamed = {
                "new_hash_player": (out_dir / "Player.bin").read_bytes(),
                "new_hash_team": (out_dir / "Team.bin").read_bytes(),
                "new_hash_special": (out_dir / "SpecialTeams.bin").read_bytes(),
            }
            resolved = _resolve_table_bytes(renamed)
            self.assertEqual(resolved["players"], renamed["new_hash_player"])
            self.assertEqual(resolved["teams"], renamed["new_hash_team"])
            self.assertEqual(resolved["special_teams"], renamed["new_hash_special"])

    def test_gui_initializes_cleanly_without_em_dashes(self) -> None:
        ui_src = (Path(__file__).parent / "eFootballDatabaseDecoder_gui.pyw").read_text(encoding="utf-8")
        self.assertNotIn("\u2014", ui_src)
        root = tk.Tk()
        root.withdraw()
        try:
            app = EFootballDatabaseDecoderApp(root)
            self.assertEqual(root.title(), f"eFootball Database Decoder v{__version__}")
            self.assertEqual(Path(app.db_out_var.get()), get_default_output_dir())
            self.assertEqual(Path(app.db_out_var.get()).name, "eFootball Database Decoder")
            self.assertTrue(app.fmt_csv_var.get())
            self.assertFalse(app.fmt_txt_var.get())
            self.assertFalse(app.include_jp_var.get())
        finally:
            root.destroy()


if __name__ == "__main__":
    unittest.main(verbosity=2)
