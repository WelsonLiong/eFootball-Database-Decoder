# eFootball Database Decoder
<img height="600" alt="eFootballDatabaseDecoder_uMeAsUWabH" src="https://github.com/user-attachments/assets/6bad3ec4-1fb8-41e7-833d-98cd572b7136" />


Fast standalone Windows GUI and CLI written in Rust (`egui`/`eframe`) to decrypt and export eFootball databases directly from your local Steam installation.

## Features
- Decrypts and unpacks eFootball v6.x database containers straight from `.cpk` archives with no external CPK tools needed.
- Merges the base database (`dt200`) with live update patches (`dt870+`) so you get current squads, transfers, and special cards.
- Exports **18 verified, update-proof database tables**:
  - **Default (Core 9)**: `players`, `teams`, `special_teams`, `player_assignments`, `coaches`, `competitions`, `stadiums`, `countries`, `player_models`
  - **Additional**: `derbies`, `competition_entries`, `category_team_lists`, `boots`, `gloves`, `balls`, `player_boots`, `player_gloves`, `coach_variations`
- Exports as **CSV**, **JSON**, **Plain TXT**, or **Raw decrypted `.bin`** (with unhashed `common/etc/pesdb/*` & `common/etc/appearance/*` paths when `Include all internal hashed .bin files` is enabled).
- Pulls cipher keys directly from `eFootball.exe` and falls back to structural detection if Konami changes internal file hashes.
- Native Dark Mode (default) and Light Mode (`View` menu) with crisp native Windows typography.

## CLI Usage (`efootball-db-cli.exe`)

```powershell
# Export all 22 tables as CSV + JSON + Raw .bin
efootball-db-cli.exe extract-db "E:\SteamLibrary\steamapps\common\eFootball" ".\output_db" --format csv json bin

# Export only Default (Core 9) tables
efootball-db-cli.exe extract-db "E:\SteamLibrary\steamapps\common\eFootball" ".\output_db" --tables core --format csv

# Extract xorshift128 cipher constants from eFootball.exe
efootball-db-cli.exe extract-keys "E:\SteamLibrary\steamapps\common\eFootball\eFootball\Binaries\Win64\eFootball.exe"
```

## Building from Source

```powershell
cargo build --release
cargo test --release
```

## Disclaimer
This tool contains no copyrighted game assets or Konami database files. It only reads files from your own local game installation.

## License
Licensed under the **GNU General Public License v3.0 (GPLv3)**. See [LICENSE](LICENSE).
