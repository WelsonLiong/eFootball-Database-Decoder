//! eFootball Database Decoder — Native Rust desktop GUI (egui/eframe).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use efootball_database_decoder::db_exporter::{
    extract_database, find_efootball_install, get_default_output_dir, validate_game_dir,
    ALL_TABLES, DEFAULT_TABLES, ExtractOptions, ExtractResult,
};
use efootball_database_decoder::update_checker::{
    fetch_latest_release, is_newer_version, load_update_state, now_unix_secs, save_update_state,
    should_auto_check, ReleaseInfo, UpdateState,
};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;

enum WorkerEvent {
    Progress {
        pct: u8,
        text: String,
    },
    Done(ExtractResult),
    Error(String),
    UpdateChecked {
        manual: bool,
        result: Result<ReleaseInfo, String>,
    },
}

struct DbDecoderApp {
    game_dir: String,
    output_dir: String,
    game_status_ok: Option<bool>,
    game_status_text: String,

    fmt_csv: bool,
    fmt_json: bool,
    fmt_txt: bool,
    fmt_bin: bool,
    include_japanese: bool,
    include_all_raw: bool,

    selected_tables: BTreeMap<String, bool>,

    busy: bool,
    progress: f32,
    status_text: String,
    log_lines: Vec<String>,
    last_output_dir: Option<PathBuf>,

    dialog_modal: Option<(String, String)>,
    about_open: bool,
    update_state: UpdateState,
    available_update: Option<ReleaseInfo>,
    update_modal: Option<ReleaseInfo>,
    update_checking: bool,

    screenshot_out: Option<PathBuf>,
    screenshot_requested: bool,
    screenshot_frames: u32,
    events: Arc<Mutex<Vec<WorkerEvent>>>,
}

impl Default for DbDecoderApp {
    fn default() -> Self {
        let defaults: HashSet<&str> = DEFAULT_TABLES.iter().copied().collect();
        let mut selected_tables = BTreeMap::new();
        for &(key, _) in ALL_TABLES {
            selected_tables.insert(key.to_string(), defaults.contains(key));
        }

        let mut app = Self {
            game_dir: String::new(),
            output_dir: get_default_output_dir().display().to_string(),
            game_status_ok: None,
            game_status_text: "Select your eFootball installation folder.".to_string(),
            fmt_csv: true,
            fmt_json: false,
            fmt_txt: false,
            fmt_bin: false,
            include_japanese: false,
            include_all_raw: false,
            selected_tables,
            busy: false,
            progress: 0.0,
            status_text: "Ready".to_string(),
            log_lines: vec!["Ready. Click 'Extract Database' to export selected tables.".to_string()],
            last_output_dir: None,
            dialog_modal: None,
            about_open: false,
            update_state: load_update_state(),
            available_update: None,
            update_modal: None,
            update_checking: false,
            screenshot_out: None,
            screenshot_requested: false,
            screenshot_frames: 0,
            events: Arc::new(Mutex::new(Vec::new())),
        };
        if let Some(found) = find_efootball_install() {
            app.game_dir = found.display().to_string();
        }
        app.refresh_game_status();
        app
    }
}

fn write_rgba_png(path: &Path, width: usize, height: usize, rgba: &[u8]) -> std::io::Result<()> {
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn crc32(data: &[u8]) -> u32 {
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }
    fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(tag);
        out.extend_from_slice(payload);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    let mut raw = Vec::with_capacity(height * (1 + width * 4));
    for y in 0..height {
        raw.push(0);
        let row = &rgba[y * width * 4..(y + 1) * width * 4];
        raw.extend_from_slice(row);
    }
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&raw)?;
    let compressed = enc.finish()?;

    let mut png = Vec::with_capacity(compressed.len() + 128);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(width as u32).to_be_bytes());
    ihdr.extend_from_slice(&(height as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    push_chunk(&mut png, b"IHDR", &ihdr);
    push_chunk(&mut png, b"IDAT", &compressed);
    push_chunk(&mut png, b"IEND", &[]);
    std::fs::write(path, png)
}

fn open_in_explorer(path: &Path) {
    #[cfg(windows)]
    {
        let _ = Command::new("explorer").arg(path).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("xdg-open").arg(path).spawn();
    }
}

impl DbDecoderApp {
    fn maybe_start_auto_update_check(&mut self, ctx: egui::Context) {
        if self.screenshot_out.is_none() && should_auto_check(&self.update_state, now_unix_secs()) {
            self.start_update_check(false, ctx);
        }
    }

    fn start_update_check(&mut self, manual: bool, ctx: egui::Context) {
        if self.update_checking {
            return;
        }
        self.update_checking = true;
        let events = Arc::clone(&self.events);
        thread::spawn(move || {
            let result = fetch_latest_release();
            if let Ok(mut q) = events.lock() {
                q.push(WorkerEvent::UpdateChecked { manual, result });
            }
            ctx.request_repaint();
        });
    }

    fn refresh_game_status(&mut self) {
        let trimmed = self.game_dir.trim();
        if trimmed.is_empty() {
            self.game_status_ok = None;
            self.game_status_text = "Select your eFootball installation folder.".to_string();
            return;
        }
        match validate_game_dir(Path::new(trimmed)) {
            Ok((exe_path, cpks)) => {
                let cpk_names = cpks
                    .iter()
                    .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                    .collect::<Vec<_>>()
                    .join(", ");
                let exe_note = if exe_path.is_some() {
                    "eFootball.exe found"
                } else {
                    "built-in keys"
                };
                self.game_status_ok = Some(true);
                self.game_status_text = format!("Found {cpk_names} ({exe_note})");
            }
            Err(_) => {
                self.game_status_ok = Some(false);
                self.game_status_text =
                    "Invalid folder (must contain the 'cpk' subfolder with dt200*.cpk).".to_string();
            }
        }
    }

    fn set_table_preset(&mut self, preset: &str) {
        let defaults: HashSet<&str> = DEFAULT_TABLES.iter().copied().collect();
        for (k, v) in &mut self.selected_tables {
            *v = match preset {
                "all" => true,
                "core" => defaults.contains(k.as_str()),
                _ => false,
            };
        }
    }

    fn selected_table_count(&self) -> usize {
        self.selected_tables.values().filter(|&&v| v).count()
    }

    fn browse_game_dir(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title("Select eFootball Installation Folder");
        let cur = Path::new(self.game_dir.trim());
        if cur.is_dir() {
            dlg = dlg.set_directory(cur);
        }
        if let Some(p) = dlg.pick_folder() {
            self.game_dir = p.display().to_string();
            self.refresh_game_status();
        }
    }

    fn browse_output_dir(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title("Select Output Folder");
        let cur = Path::new(self.output_dir.trim());
        if cur.is_dir() {
            dlg = dlg.set_directory(cur);
        }
        if let Some(p) = dlg.pick_folder() {
            self.output_dir = p.display().to_string();
        }
    }

    fn start_extract(&mut self, ctx: egui::Context) {
        let game_dir = self.game_dir.trim().to_string();
        let output_dir = self.output_dir.trim().to_string();
        if game_dir.is_empty() {
            self.dialog_modal = Some((
                "Missing Folder".to_string(),
                "Select your eFootball installation folder.".to_string(),
            ));
            return;
        }
        if output_dir.is_empty() {
            self.dialog_modal = Some((
                "Missing Output".to_string(),
                "Select an output folder.".to_string(),
            ));
            return;
        }
        if !(self.fmt_csv || self.fmt_json || self.fmt_txt || self.fmt_bin) {
            self.dialog_modal = Some((
                "No Format".to_string(),
                "Select at least one output format (CSV, JSON, TXT, or Raw .bin).".to_string(),
            ));
            return;
        }
        let chosen: HashSet<String> = self
            .selected_tables
            .iter()
            .filter_map(|(k, &v)| v.then_some(k.clone()))
            .collect();
        if (self.fmt_csv || self.fmt_json || self.fmt_txt) && chosen.is_empty() {
            self.dialog_modal = Some((
                "No Tables".to_string(),
                "Select at least one database table to export.".to_string(),
            ));
            return;
        }

        let opts = ExtractOptions {
            export_csv: self.fmt_csv,
            export_json: self.fmt_json,
            export_txt: self.fmt_txt,
            export_raw_bin: self.fmt_bin,
            tables: Some(chosen),
            include_japanese: self.include_japanese,
            include_all_raw_bins: self.fmt_bin && self.include_all_raw,
            auto_load_keys: true,
        };

        self.busy = true;
        self.progress = 0.0;
        self.status_text = "Working...".to_string();
        self.log_lines.clear();
        self.log_lines.push(format!("Source: {game_dir}"));
        self.log_lines.push(format!("Output: {output_dir}"));

        let events = Arc::clone(&self.events);
        thread::spawn(move || {
            let res = extract_database(Path::new(&game_dir), Path::new(&output_dir), &opts, |pct, msg| {
                if let Ok(mut q) = events.lock() {
                    q.push(WorkerEvent::Progress {
                        pct,
                        text: msg.to_string(),
                    });
                }
                ctx.request_repaint();
            });
            if let Ok(mut q) = events.lock() {
                match res {
                    Ok(r) => q.push(WorkerEvent::Done(r)),
                    Err(e) => q.push(WorkerEvent::Error(e)),
                }
            }
            ctx.request_repaint();
        });
    }

    fn drain_events(&mut self) {
        let drained: Vec<WorkerEvent> = match self.events.lock() {
            Ok(mut q) => q.drain(..).collect(),
            Err(_) => Vec::new(),
        };
        for ev in drained {
            match ev {
                WorkerEvent::Progress { pct, text } => {
                    self.progress = (pct as f32 / 100.0).clamp(0.0, 1.0);
                    self.status_text = text.clone();
                    self.log_lines.push(format!("[{pct:3}%] {text}"));
                }
                WorkerEvent::Done(res) => {
                    self.busy = false;
                    self.progress = 1.0;
                    self.status_text = format!("Done ({} files written)", res.files_written.len());
                    self.last_output_dir = Some(res.output_dir.clone());
                    self.log_lines.push(String::new());
                    self.log_lines.push(format!(
                        "Export complete -> {}",
                        res.output_dir.display()
                    ));
                    for &(key, label) in ALL_TABLES {
                        if let Some(&n) = res.counts.get(key) {
                            self.log_lines.push(format!("  {label:<22} : {n:>7} rows"));
                        }
                    }
                    self.log_lines
                        .push(format!("Total files written: {}", res.files_written.len()));
                }
                WorkerEvent::Error(err) => {
                    self.busy = false;
                    self.progress = 0.0;
                    self.status_text = "Error".to_string();
                    self.log_lines.push(format!("ERROR: {err}"));
                    self.dialog_modal = Some(("Extraction Failed".to_string(), err));
                }
                WorkerEvent::UpdateChecked { manual, result } => {
                    self.update_checking = false;
                    match result {
                        Ok(info) => {
                            self.update_state.last_checked_unix = now_unix_secs();
                            save_update_state(&self.update_state);
                            let newer = is_newer_version(env!("CARGO_PKG_VERSION"), &info.tag_name);
                            let skipped = self
                                .update_state
                                .skipped_version
                                .as_deref()
                                .map(|s| s == info.tag_name)
                                .unwrap_or(false);
                            if newer {
                                self.available_update = Some(info.clone());
                                if manual || !skipped {
                                    self.update_modal = Some(info);
                                }
                            } else if manual {
                                self.dialog_modal = Some((
                                    "Up to Date".to_string(),
                                    format!(
                                        "You are running the latest version (v{}).",
                                        env!("CARGO_PKG_VERSION")
                                    ),
                                ));
                            }
                        }
                        Err(e) => {
                            if manual {
                                self.dialog_modal = Some(("Update Check Failed".to_string(), e));
                            }
                        }
                    }
                }
            }
        }
    }
}

fn section_frame(is_dark: bool) -> egui::Frame {
    let fill = if is_dark {
        egui::Color32::from_rgb(36, 36, 38)
    } else {
        egui::Color32::WHITE
    };
    let stroke = if is_dark {
        egui::Color32::from_rgb(56, 56, 60)
    } else {
        egui::Color32::from_rgb(214, 218, 224)
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, stroke))
        .corner_radius(5.0)
        .inner_margin(egui::Margin::symmetric(12, 9))
}

impl eframe::App for DbDecoderApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.drain_events();

        let is_dark = ctx.theme() == egui::Theme::Dark;
        let cur_style = ctx.style_of(ctx.theme());
        let modal_fill = if is_dark {
            egui::Color32::from_rgb(37, 37, 38)
        } else {
            egui::Color32::WHITE
        };
        let modal_stroke = if is_dark {
            egui::Color32::from_rgb(72, 72, 76)
        } else {
            egui::Color32::from_rgb(185, 190, 198)
        };
        let modal_text = if is_dark {
            egui::Color32::from_rgb(232, 232, 232)
        } else {
            egui::Color32::BLACK
        };
        let muted_text = if is_dark {
            egui::Color32::from_rgb(160, 164, 172)
        } else {
            egui::Color32::from_rgb(80, 86, 96)
        };
        let accent_blue = egui::Color32::from_rgb(38, 79, 120);

        // Top menu bar (matching eFootball CPK Manager)
        egui::Panel::top("menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    ui.set_min_width(210.0);
                    if ui
                        .add_enabled(!self.busy, egui::Button::new("Browse Game Folder..."))
                        .clicked()
                    {
                        ui.close();
                        self.browse_game_dir();
                    }
                    if ui
                        .add_enabled(!self.busy, egui::Button::new("Browse Output Folder..."))
                        .clicked()
                    {
                        ui.close();
                        self.browse_output_dir();
                    }
                    let has_out = self
                        .last_output_dir
                        .as_ref()
                        .map(|p| p.exists())
                        .unwrap_or(false);
                    if ui
                        .add_enabled(has_out, egui::Button::new("Open Output Folder"))
                        .clicked()
                    {
                        ui.close();
                        if let Some(p) = &self.last_output_dir {
                            open_in_explorer(p);
                        }
                    }
                    ui.separator();
                    if ui.button("Exit").clicked() {
                        ui.close();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });

                ui.menu_button("View", |ui| {
                    ui.set_min_width(150.0);
                    if ui.selectable_label(is_dark, "Dark Mode").clicked() {
                        self.update_state.theme = "dark".to_string();
                        save_update_state(&self.update_state);
                        ctx.set_theme(egui::ThemePreference::Dark);
                        ui.close();
                    }
                    if ui.selectable_label(!is_dark, "Light Mode").clicked() {
                        self.update_state.theme = "light".to_string();
                        save_update_state(&self.update_state);
                        ctx.set_theme(egui::ThemePreference::Light);
                        ui.close();
                    }
                });

                ui.menu_button("Help", |ui| {
                    ui.set_min_width(220.0);
                    let check_label = if self.update_checking {
                        "Checking for Updates..."
                    } else {
                        "Check for Updates..."
                    };
                    if ui
                        .add_enabled(!self.update_checking, egui::Button::new(check_label))
                        .clicked()
                    {
                        ui.close();
                        self.start_update_check(true, ctx.clone());
                    }
                    if ui
                        .checkbox(
                            &mut self.update_state.auto_check,
                            "Check for Updates Automatically",
                        )
                        .changed()
                    {
                        save_update_state(&self.update_state);
                    }
                    ui.separator();
                    if ui.button("About...").clicked() {
                        ui.close();
                        self.about_open = true;
                    }
                });

                if let Some(info) = self.available_update.clone() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn = egui::Button::new(
                            egui::RichText::new(format!("Update available: {}", info.tag_name))
                                .size(12.0)
                                .color(egui::Color32::WHITE),
                        )
                        .fill(accent_blue);
                        if ui.add(btn).clicked() {
                            self.update_modal = Some(info);
                        }
                    });
                }
            });
        });

        // Bottom action + progress bar
        egui::Panel::bottom("bottom_bar").show(ui, |ui| {
            ui.add_space(4.0);
            let pb = egui::ProgressBar::new(self.progress).desired_height(10.0);
            ui.add(if self.busy && self.progress == 0.0 {
                pb.animate(true)
            } else {
                pb
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let extract_btn = egui::Button::new(
                    egui::RichText::new("Extract Database")
                        .strong()
                        .color(egui::Color32::WHITE),
                )
                .fill(accent_blue);
                if ui
                    .add_enabled(!self.busy, extract_btn.min_size(egui::vec2(140.0, 28.0)))
                    .clicked()
                {
                    self.start_extract(ctx.clone());
                }

                let has_out = self
                    .last_output_dir
                    .as_ref()
                    .map(|p| p.exists())
                    .unwrap_or(false)
                    && !self.busy;
                if ui
                    .add_enabled(
                        has_out,
                        egui::Button::new("Open Output").min_size(egui::vec2(100.0, 28.0)),
                    )
                    .clicked()
                {
                    if let Some(p) = &self.last_output_dir {
                        open_in_explorer(p);
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(&self.status_text).color(muted_text));
                });
            });
            ui.add_space(4.0);
        });

        // Main content
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(2.0);

            // 1. Folders section
            section_frame(is_dark).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Paths").strong());
                ui.add_space(4.0);
                let input_w = (ui.available_width() - 200.0).max(260.0);
                egui::Grid::new("paths_grid")
                    .num_columns(3)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("eFootball Folder");
                        let resp = ui.add_sized(
                            [input_w, 22.0],
                            egui::TextEdit::singleline(&mut self.game_dir),
                        );
                        if resp.changed() {
                            self.refresh_game_status();
                        }
                        if ui
                            .add_enabled(!self.busy, egui::Button::new("Browse..."))
                            .clicked()
                        {
                            self.browse_game_dir();
                        }
                        ui.end_row();

                        ui.label("");
                        let status_color = match self.game_status_ok {
                            Some(true) => {
                                if is_dark {
                                    egui::Color32::from_rgb(102, 204, 138)
                                } else {
                                    egui::Color32::from_rgb(20, 118, 56)
                                }
                            }
                            Some(false) => {
                                if is_dark {
                                    egui::Color32::from_rgb(235, 168, 72)
                                } else {
                                    egui::Color32::from_rgb(176, 92, 0)
                                }
                            }
                            None => muted_text,
                        };
                        ui.label(
                            egui::RichText::new(&self.game_status_text)
                                .size(11.5)
                                .color(status_color),
                        );
                        ui.label("");
                        ui.end_row();

                        ui.label("Output Folder");
                        ui.add_sized(
                            [input_w, 22.0],
                            egui::TextEdit::singleline(&mut self.output_dir),
                        );
                        if ui
                            .add_enabled(!self.busy, egui::Button::new("Browse..."))
                            .clicked()
                        {
                            self.browse_output_dir();
                        }
                        ui.end_row();
                    });
            });

            ui.add_space(8.0);

            // 2. Output Formats & Options
            section_frame(is_dark).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Output Format & Options").strong());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.fmt_csv, "CSV");
                    ui.add_space(10.0);
                    ui.checkbox(&mut self.fmt_json, "JSON");
                    ui.add_space(10.0);
                    ui.checkbox(&mut self.fmt_txt, "Plain TXT");
                    ui.add_space(10.0);
                    if ui.checkbox(&mut self.fmt_bin, "Raw .bin").changed() && !self.fmt_bin {
                        self.include_all_raw = false;
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.include_japanese, "Include Japanese names");
                    ui.add_space(14.0);
                    ui.add_enabled(
                        self.fmt_bin,
                        egui::Checkbox::new(
                            &mut self.include_all_raw,
                            "Include all internal hashed .bin files",
                        ),
                    );
                });
            });

            ui.add_space(8.0);

            // 3. Database Tables (22 verified tables, Core 9 default)
            section_frame(is_dark).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Database Tables").strong());
                    ui.add_space(8.0);
                    if ui
                        .add_enabled(!self.busy, egui::Button::new("Default"))
                        .clicked()
                    {
                        self.set_table_preset("core");
                    }
                    if ui
                        .add_enabled(!self.busy, egui::Button::new("Select All"))
                        .clicked()
                    {
                        self.set_table_preset("all");
                    }
                    if ui
                        .add_enabled(!self.busy, egui::Button::new("Clear"))
                        .clicked()
                    {
                        self.set_table_preset("none");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} / {} selected",
                                self.selected_table_count(),
                                ALL_TABLES.len()
                            ))
                            .size(11.5)
                            .color(muted_text),
                        );
                    });
                });
                ui.add_space(6.0);

                egui::ScrollArea::vertical()
                    .id_salt("tables_scroll")
                    .max_height(225.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let col_w = (ui.available_width() / 3.0 - 8.0).max(160.0);
                        let rows: [&[(&str, &str)]; 8] = [
                            // Core 9
                            &[("players", "Players"), ("teams", "Teams"), ("special_teams", "Special Teams")],
                            &[("player_assignments", "Player Assignments"), ("coaches", "Coaches"), ("competitions", "Competitions")],
                            &[("stadiums", "Stadiums"), ("countries", "Countries"), ("player_models", "Face / Model IDs")],
                            // Clubs & Competitions
                            &[("derbies", "Derbies"), ("competition_entries", "Competition Entries"), ("category_team_lists", "Category Team Lists")],
                            // Equipment & Player Gear
                            &[("boots", "Boots"), ("gloves", "Gloves"), ("balls", "Balls")],
                            &[("player_boots", "Player Boots"), ("player_gloves", "Player Gloves"), ("playercard_conv", "Playercard Filenames")],
                            // Variations & Removals
                            &[("coach_variations", "Coach Variations"), ("special_assignment_kinds", "Assignment Kinds")],
                            &[("deleted_players", "Deleted Players"), ("deleted_coaches", "Deleted Coaches")],
                        ];
                        egui::Grid::new("tables_grid")
                            .num_columns(3)
                            .min_col_width(col_w)
                            .spacing([8.0, 4.0])
                            .show(ui, |ui| {
                                for row in rows.iter() {
                                    for &(key, label) in *row {
                                        if let Some(checked) = self.selected_tables.get_mut(key) {
                                            ui.add_enabled(
                                                !self.busy,
                                                egui::Checkbox::new(checked, label),
                                            );
                                        }
                                    }
                                    ui.end_row();
                                }
                            });
                    });
            });

            ui.add_space(8.0);

            // 4. Activity Log
            let log_bg = if is_dark {
                egui::Color32::from_rgb(24, 24, 24)
            } else {
                egui::Color32::WHITE
            };
            let log_stroke = if is_dark {
                egui::Color32::from_rgb(56, 56, 60)
            } else {
                egui::Color32::from_rgb(214, 218, 224)
            };
            egui::Frame::new()
                .fill(log_bg)
                .stroke(egui::Stroke::new(1.0, log_stroke))
                .corner_radius(5.0)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    let avail_h = ui.available_height().max(90.0);
                    egui::ScrollArea::vertical()
                        .id_salt("log_scroll")
                        .stick_to_bottom(true)
                        .max_height(avail_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for line in &self.log_lines {
                                ui.label(
                                    egui::RichText::new(line)
                                        .family(egui::FontFamily::Monospace)
                                        .size(12.0),
                                );
                            }
                        });
                });
        });

        // Message modal
        if let Some((title, msg)) = self.dialog_modal.clone() {
            let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Enter));
            let mut open = true;
            let mut close = false;
            egui::Window::new(egui::RichText::new(title).strong().color(modal_text))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .frame(
                    egui::Frame::window(&cur_style)
                        .inner_margin(egui::Margin::same(16))
                        .corner_radius(6.0)
                        .fill(modal_fill)
                        .stroke(egui::Stroke::new(1.0, modal_stroke)),
                )
                .open(&mut open)
                .show(&ctx, |ui| {
                    ui.set_width(380.0);
                    ui.add(egui::Label::new(egui::RichText::new(msg).color(modal_text)).wrap());
                    ui.add_space(12.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_sized([76.0, 26.0], egui::Button::new("OK")).clicked() {
                            close = true;
                        }
                    });
                });
            if !open || esc || close {
                self.dialog_modal = None;
            }
        }

        // About modal
        if self.about_open {
            let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            let mut open = true;
            egui::Window::new(
                egui::RichText::new("About eFootball Database Decoder")
                    .strong()
                    .color(modal_text),
            )
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(
                egui::Frame::window(&cur_style)
                    .inner_margin(egui::Margin::same(18))
                    .corner_radius(6.0)
                    .fill(modal_fill)
                    .stroke(egui::Stroke::new(1.0, modal_stroke)),
            )
            .open(&mut open)
            .show(&ctx, |ui| {
                ui.set_width(400.0);
                ui.label(
                    egui::RichText::new(format!(
                        "eFootball Database Decoder v{}",
                        env!("CARGO_PKG_VERSION")
                    ))
                    .size(15.0)
                    .strong()
                    .color(modal_text),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Fast standalone Rust decryptor and exporter for eFootball databases.\nSupports 22 verified tables in CSV, JSON, TXT, and Raw .bin formats.",
                    )
                    .color(muted_text),
                );
                ui.add_space(12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_sized([76.0, 26.0], egui::Button::new("Close")).clicked() {
                        self.about_open = false;
                    }
                });
            });
            if !open || esc {
                self.about_open = false;
            }
        }

        // Update modal
        if let Some(info) = self.update_modal.clone() {
            let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            let mut open = true;
            let mut close = false;
            egui::Window::new(egui::RichText::new("Update Available").strong().color(modal_text))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .frame(
                    egui::Frame::window(&cur_style)
                        .inner_margin(egui::Margin::same(18))
                        .corner_radius(6.0)
                        .fill(modal_fill)
                        .stroke(egui::Stroke::new(1.0, modal_stroke)),
                )
                .open(&mut open)
                .show(&ctx, |ui| {
                    ui.set_width(440.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "A new version of eFootball Database Decoder is available: {}",
                            info.tag_name
                        ))
                        .strong()
                        .color(modal_text),
                    );
                    ui.label(
                        egui::RichText::new(format!("Current version: v{}", env!("CARGO_PKG_VERSION")))
                            .color(muted_text),
                    );
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button("Skip This Version").clicked() {
                            self.update_state.skipped_version = Some(info.tag_name.clone());
                            save_update_state(&self.update_state);
                            self.available_update = None;
                            close = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let dl = egui::Button::new(
                                egui::RichText::new("Open Release Page")
                                    .strong()
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(accent_blue);
                            if ui.add_sized([140.0, 26.0], dl).clicked() {
                                ctx.open_url(egui::OpenUrl::new_tab(&info.html_url));
                                close = true;
                            }
                            if ui.add_sized([76.0, 26.0], egui::Button::new("Close")).clicked() {
                                close = true;
                            }
                        });
                    });
                });
            if !open || esc || close {
                self.update_modal = None;
            }
        }

        // Optional automated screenshot capture (--screenshot <path.png>)
        if let Some(out_path) = self.screenshot_out.clone() {
            if !self.busy {
                self.screenshot_frames += 1;
                if self.screenshot_frames >= 6 && !self.screenshot_requested {
                    self.screenshot_requested = true;
                    self.screenshot_out = None;
                    let ctx_close = ctx.clone();
                    ctx.request_screenshot(move |img| {
                        let [w, h] = img.resolution();
                        let mut rgba = Vec::with_capacity(w * h * 4);
                        for px in img.pixels() {
                            rgba.extend_from_slice(&px.to_array());
                        }
                        let _ = write_rgba_png(&out_path, w, h, &rgba);
                        ctx_close.send_viewport_cmd(egui::ViewportCommand::Close);
                        ctx_close.request_repaint();
                    });
                }
                ctx.request_repaint();
            }
        }
    }
}

fn configure_ui(ctx: &egui::Context, start_light: bool) {
    let mut fonts = egui::FontDefinitions::default();
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert(
            "segoe_ui".to_owned(),
            egui::FontData::from_owned(bytes).into(),
        );
        if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            fam.insert(0, "segoe_ui".to_owned());
        }
    }
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\consola.ttf") {
        fonts.font_data.insert(
            "consolas".to_owned(),
            egui::FontData::from_owned(bytes).into(),
        );
        if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
            fam.insert(0, "consolas".to_owned());
        }
    }
    ctx.set_fonts(fonts);

    let text_light = egui::Color32::from_rgb(232, 232, 232);
    let mut dark = egui::Visuals::dark();
    dark.panel_fill = egui::Color32::from_rgb(30, 30, 30);
    dark.window_fill = egui::Color32::from_rgb(37, 37, 38);
    dark.extreme_bg_color = egui::Color32::from_rgb(24, 24, 24);
    dark.faint_bg_color = egui::Color32::from_rgb(36, 36, 38);
    dark.widgets.noninteractive.fg_stroke.color = text_light;
    dark.widgets.inactive.fg_stroke.color = text_light;
    dark.widgets.hovered.fg_stroke.color = egui::Color32::WHITE;
    dark.widgets.active.fg_stroke.color = egui::Color32::WHITE;
    dark.selection.bg_fill = egui::Color32::from_rgb(38, 79, 120);
    dark.selection.stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
    ctx.set_visuals_of(egui::Theme::Dark, dark);

    let mut light = egui::Visuals::light();
    light.panel_fill = egui::Color32::from_rgb(245, 245, 247);
    light.window_fill = egui::Color32::WHITE;
    light.extreme_bg_color = egui::Color32::from_rgb(250, 251, 253);
    light.faint_bg_color = egui::Color32::from_rgb(244, 246, 249);
    light.widgets.noninteractive.fg_stroke.color = egui::Color32::BLACK;
    light.widgets.inactive.fg_stroke.color = egui::Color32::BLACK;
    light.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(194, 199, 208));
    light.widgets.hovered.fg_stroke.color = egui::Color32::BLACK;
    light.widgets.active.fg_stroke.color = egui::Color32::BLACK;
    light.selection.bg_fill = egui::Color32::from_rgb(204, 228, 247);
    light.selection.stroke = egui::Stroke::new(1.0, egui::Color32::BLACK);
    ctx.set_visuals_of(egui::Theme::Light, light);

    ctx.set_theme(if start_light {
        egui::ThemePreference::Light
    } else {
        egui::ThemePreference::Dark
    });

    ctx.all_styles_mut(|style| {
        style.interaction.selectable_labels = false;
        style.text_styles.insert(
            egui::TextStyle::Body,
            egui::FontId::new(13.0, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Button,
            egui::FontId::new(13.0, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Small,
            egui::FontId::new(11.5, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Heading,
            egui::FontId::new(15.0, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Monospace,
            egui::FontId::new(12.5, egui::FontFamily::Monospace),
        );
    });
}

fn main() -> eframe::Result<()> {
    let mut cli_theme: Option<bool> = None;
    let mut screenshot_out: Option<PathBuf> = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--light" {
            cli_theme = Some(true);
        } else if arg == "--dark" {
            cli_theme = Some(false);
        } else if arg == "--screenshot" {
            screenshot_out = args.next().map(PathBuf::from);
        }
    }

    let app_title = format!("eFootball Database Decoder v{}", env!("CARGO_PKG_VERSION"));
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(app_title.clone())
        .with_inner_size([760.0, 720.0])
        .with_min_inner_size([660.0, 640.0]);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon.png")) {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        &app_title,
        options,
        Box::new(move |cc| {
            let mut app = DbDecoderApp::default();
            app.screenshot_out = screenshot_out;
            let start_light = cli_theme.unwrap_or_else(|| app.update_state.theme == "light");
            configure_ui(&cc.egui_ctx, start_light);
            app.maybe_start_auto_update_check(cc.egui_ctx.clone());
            Ok(Box::new(app))
        }),
    )
}
