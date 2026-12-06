//! Command-line interface for eFootball Database Decoder.

use clap::{Parser, Subcommand};
use efootball_database_decoder::container::extract_keys_from_exe;
use efootball_database_decoder::db_exporter::{
    extract_database, ALL_TABLES, DEFAULT_TABLES, ExtractOptions,
};
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "efootball-db-cli",
    version,
    about = "Extract and decrypt eFootball databases directly from local CPK archives"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Extract eFootball database directly from game installation folder
    ExtractDb {
        /// Path to eFootball installation folder
        game_dir: PathBuf,
        /// Output directory
        output: PathBuf,
        /// Output format(s): csv, json, txt, bin
        #[arg(long, num_args = 1.., default_values_t = vec!["csv".to_string()])]
        format: Vec<String>,
        /// Tables to export: all, core, or individual table keys
        #[arg(long, num_args = 1.., default_values_t = vec!["all".to_string()])]
        tables: Vec<String>,
        /// Include Japanese name columns
        #[arg(long)]
        include_japanese: bool,
        /// Also write all internal hashed raw .bin files
        #[arg(long)]
        all_raw: bool,
    },
    /// Extract xorshift128 cipher constants from eFootball.exe
    ExtractKeys {
        /// Path to eFootball.exe
        exe: PathBuf,
    },
}

fn main() {
    let cli = Cli::parse();
    let code = match cli.command {
        Commands::ExtractDb {
            game_dir,
            output,
            format,
            tables,
            include_japanese,
            all_raw,
        } => {
            let fmts: HashSet<String> = format.iter().map(|s| s.to_ascii_lowercase()).collect();
            let valid_keys: HashSet<&str> = ALL_TABLES.iter().map(|(k, _)| *k).collect();
            let selected_tables = if tables.iter().any(|t| t.eq_ignore_ascii_case("all")) {
                None
            } else if tables.iter().any(|t| t.eq_ignore_ascii_case("core")) {
                Some(DEFAULT_TABLES.iter().map(|s| (*s).to_string()).collect())
            } else {
                let mut set = HashSet::new();
                for t in &tables {
                    if !valid_keys.contains(t.as_str()) {
                        eprintln!("Unknown table: {t}");
                        std::process::exit(2);
                    }
                    set.insert(t.clone());
                }
                Some(set)
            };

            let opts = ExtractOptions {
                export_csv: fmts.contains("csv"),
                export_json: fmts.contains("json"),
                export_txt: fmts.contains("txt"),
                export_raw_bin: fmts.contains("bin") || fmts.contains("raw"),
                tables: selected_tables,
                include_japanese,
                include_all_raw_bins: all_raw,
                auto_load_keys: true,
            };

            match extract_database(&game_dir, &output, &opts, |pct, msg| {
                println!("[{pct:3}%] {msg}");
            }) {
                Ok(res) => {
                    let summary = res
                        .counts
                        .iter()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    println!("Done ({summary}) -> {}", res.output_dir.display());
                    0
                }
                Err(e) => {
                    eprintln!("Error: {e}");
                    1
                }
            }
        }
        Commands::ExtractKeys { exe } => match extract_keys_from_exe(&exe) {
            Ok(info) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&info).unwrap_or_else(|_| "{}".to_string())
                );
                0
            }
            Err(e) => {
                eprintln!("Error: {e}");
                1
            }
        },
    };
    std::process::exit(code);
}
