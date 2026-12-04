# eFootball Database Decoder

Extract and convert eFootball player and team databases directly from your local Steam installation with zero third-party dependencies.

<img width="702" height="632" alt="image" src="https://github.com/user-attachments/assets/51906340-d5ad-4569-a16e-126fdf55c303" />


## Features
- Decrypts and unpacks eFootball v6.x database containers straight from `.cpk` archives, no external CPK tools needed (tested on v6.2.0.0).
- Merges the base database (`dt200`) with live update patches (`dt870+`) so you get current squads, transfers, and special cards.
- Exports 9 database tables: Players, Teams, Special Teams, Player Assignments, Coaches, Competitions, Stadiums, Countries, and Face / Model IDs.
- Exports as CSV, JSON, plain TXT, or raw decrypted `.bin` files.
- Pulls cipher keys directly from `eFootball.exe` and falls back to binary structure detection if Konami changes internal file hashes in future updates.
- Runs with zero third-party dependencies (standard Python 3.10+, or build a standalone `.exe`).

## Quick Start

### Option A: Standalone `.exe` (Windows)
Download `eFootballDatabaseDecoder.exe` from Releases and double-click it to run.

### Option B: Run from Source
Requires Python 3.10+ (standard library only, no `pip install` required):
1. Double-click **`eFootballDatabaseDecoder_gui.pyw`** (your eFootball folder is detected automatically on launch, or click **Browse...**).
3. Choose output format(s) (`CSV`, `JSON`, `TXT`, `Raw .bin`) and click **Extract Database**.
4. Files are saved to `Documents\eFootball Database Decoder` by default.

## Exported Table Columns
- **`players.{csv,json,txt}`**: `player_id`, `commentary_tag` (`Rxxxxxx`), `name`, `shirt_name`, `position`, `height_cm`, `weight_kg` *(+ `japanese_name` if enabled)*
- **`teams.{csv,json,txt}`**: `team_id`, `commentary_tag` (`Fxxxx`), `name_en`, `abbr` *(+ `name_jp` if enabled)*
- **`special_teams.{csv,json,txt}`**: `entry_id`, `base_team_id`, `name`
- **`player_assignments.{csv,json,txt}`**: `entry_id`, `team_id`, `player_id`, `shirt_number`, `order_index`, `role_mask`, `is_captain`, `is_penalty_taker`
- **`coaches.{csv,json,txt}`**: `coach_id`, `name` *(+ `japanese_name` if enabled)*
- **`competitions.{csv,json,txt}`**: `competition_id`, `name_en`
- **`stadiums.{csv,json,txt}`**: `stadium_id`, `name_en`
- **`countries.{csv,json,txt}`**: `country_id`, `name_en` *(+ `name_jp` if enabled)*
- **`player_models.{csv,json,txt}`**: `player_id`, `model_id`

## Command-Line Usage (`eFootballDatabaseDecoder_cli.py`)

```bash
python eFootballDatabaseDecoder_cli.py --version
python eFootballDatabaseDecoder_cli.py extract-db "E:\SteamLibrary\steamapps\common\eFootball" ".\output_db" --format csv json txt bin
python eFootballDatabaseDecoder_cli.py extract-keys "E:\SteamLibrary\steamapps\common\eFootball\eFootball\Binaries\Win64\eFootball.exe"
```

## Building the Standalone `.exe`
```bash
pip install pyinstaller
build_exe.bat
```

## Disclaimer
This tool contains no copyrighted game assets or Konami database files. It only reads files from your own local game installation.

## License
Licensed under the **GNU General Public License v3.0 (GPLv3)**. See [LICENSE](LICENSE).
