"""Command-line interface for eFootball Database Decoder."""

from __future__ import annotations

import argparse
import json

from container import extract_keys_from_exe
from db_exporter import ALL_TABLES, extract_database
from version import __version__


def _cmd_extract_db(args: argparse.Namespace) -> int:
    fmts = {f.lower() for f in args.format}
    selected_tables = None if "all" in args.tables else args.tables
    result = extract_database(
        args.game_dir,
        args.output,
        export_csv="csv" in fmts,
        export_json="json" in fmts,
        export_txt="txt" in fmts,
        export_raw_bin="bin" in fmts or "raw" in fmts,
        tables=selected_tables,
        include_japanese=args.include_japanese,
        include_all_raw_bins=args.all_raw,
        progress=lambda pct, msg: print(f"[{pct:3d}%] {msg}"),
    )
    summary = ", ".join(f"{k}={v}" for k, v in result["counts"].items())
    print(f"Done ({summary}) -> {result['output_dir']}")
    return 0


def _cmd_extract_keys(args: argparse.Namespace) -> int:
    info = extract_keys_from_exe(args.exe)
    print(json.dumps({k: v for k, v in info.items() if k != "variants_int"}, indent=2))
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="eFootball Database Decoder CLI")
    parser.add_argument("--version", action="version", version=f"%(prog)s {__version__}")
    sub = parser.add_subparsers(dest="command", required=True)

    p_db = sub.add_parser("extract-db", help="Extract eFootball database directly from game folder")
    p_db.add_argument("game_dir", help="Path to eFootball installation folder")
    p_db.add_argument("output", help="Output folder")
    p_db.add_argument(
        "--format",
        nargs="+",
        choices=["csv", "json", "txt", "bin"],
        default=["csv"],
        help="Output format(s): csv, json, txt, bin (default: csv)",
    )
    p_db.add_argument(
        "--tables",
        nargs="+",
        choices=["all", *(k for k, _ in ALL_TABLES)],
        default=["all"],
        help="Tables to export (default: all)",
    )
    p_db.add_argument(
        "--include-japanese", action="store_true", help="Include Japanese name columns"
    )
    p_db.add_argument("--all-raw", action="store_true", help="Also write all ~3,000 hashed raw .bin files")
    p_db.set_defaults(func=_cmd_extract_db)

    p_keys = sub.add_parser("extract-keys", help="Extract cipher constants from eFootball.exe")
    p_keys.add_argument("exe", help="Path to eFootball.exe")
    p_keys.set_defaults(func=_cmd_extract_keys)

    return parser


def main() -> int:
    parser = build_parser()
    args = parser.parse_args()
    return args.func(args)


if __name__ == "__main__":
    raise SystemExit(main())
