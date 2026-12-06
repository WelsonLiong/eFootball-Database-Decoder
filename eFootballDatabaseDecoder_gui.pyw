"""eFootball Database Decoder desktop application."""

from __future__ import annotations

import ctypes
import os
from pathlib import Path
import sys
import threading
import tkinter as tk
from tkinter import filedialog, messagebox, scrolledtext, ttk

from db_exporter import (
    ALL_TABLES,
    DEFAULT_TABLES,
    extract_database,
    find_efootball_install,
    get_default_output_dir,
    validate_game_dir,
)
from version import __version__


def _enable_high_dpi() -> None:
    if os.name != "nt":
        return
    try:
        ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID(
            "WelsonLiong.eFootballDatabaseDecoder.1.0"
        )
    except Exception:
        pass
    try:
        ctypes.windll.shcore.SetProcessDpiAwareness(1)
    except Exception:
        pass


def _resource_path(filename: str) -> Path:
    base = Path(getattr(sys, "_MEIPASS", Path(__file__).parent))
    return base / filename


class EFootballDatabaseDecoderApp:
    """Clean desktop GUI for extracting eFootball databases."""

    def __init__(self, root: tk.Tk) -> None:
        self.root = root
        self.root.title(f"eFootball Database Decoder v{__version__}")
        self.root.geometry("700x600")
        self.root.resizable(False, False)

        ico_path = _resource_path("icon.ico")
        ico_loaded = False
        if os.name == "nt" and ico_path.is_file():
            try:
                self.root.iconbitmap(str(ico_path))
                self.root.iconbitmap(default=str(ico_path))
                ico_loaded = True
            except Exception:
                pass
        if not ico_loaded:
            icon_path = _resource_path("icon.png")
            if icon_path.is_file():
                self._icon_img = tk.PhotoImage(file=str(icon_path))
                self.root.iconphoto(True, self._icon_img)

        self._configure_styles()

        self.game_dir_var = tk.StringVar()
        self.db_out_var = tk.StringVar(value=str(get_default_output_dir()))
        self.fmt_csv_var = tk.BooleanVar(value=True)
        self.fmt_json_var = tk.BooleanVar(value=False)
        self.fmt_txt_var = tk.BooleanVar(value=False)
        self.fmt_bin_var = tk.BooleanVar(value=False)
        self.include_jp_var = tk.BooleanVar(value=False)
        self.all_raw_var = tk.BooleanVar(value=False)
        self.table_vars: dict[str, tk.BooleanVar] = {
            key: tk.BooleanVar(value=(key in DEFAULT_TABLES)) for key, _ in ALL_TABLES
        }
        self.last_output_dir: Path | None = None

        self._build_ui()
        self._auto_detect_game()

    def _configure_styles(self) -> None:
        style = ttk.Style(self.root)
        for theme in ("vista", "xpnative", "clam"):
            if theme in style.theme_names():
                style.theme_use(theme)
                break
        style.configure("Section.TLabelframe.Label", font=("Segoe UI", 9, "bold"))
        style.configure("Primary.TButton", font=("Segoe UI", 9, "bold"), padding=(14, 6))
        style.configure("Muted.TLabel", font=("Segoe UI", 8), foreground="#555555")
        style.configure("Good.TLabel", font=("Segoe UI", 8), foreground="#1b7f3a")
        style.configure("Warn.TLabel", font=("Segoe UI", 8), foreground="#b54708")

    def _build_ui(self) -> None:
        outer = ttk.Frame(self.root, padding=14)
        outer.pack(fill=tk.BOTH, expand=True)

        # Game Folder
        sec_game = ttk.LabelFrame(outer, text="Game Folder", style="Section.TLabelframe", padding=10)
        sec_game.pack(fill=tk.X, pady=(0, 8))
        sec_game.columnconfigure(0, weight=1)

        ttk.Entry(sec_game, textvariable=self.game_dir_var).grid(row=0, column=0, sticky=tk.EW, padx=(0, 6))
        self.game_dir_var.trace_add("write", lambda *_: self._refresh_game_status())

        ttk.Button(sec_game, text="Browse...", command=self._browse_game_dir).grid(row=0, column=1)

        self.game_status_lbl = ttk.Label(sec_game, text="", style="Muted.TLabel")
        self.game_status_lbl.grid(row=1, column=0, columnspan=2, sticky=tk.W, pady=(5, 0))

        # Output & Formats
        sec_out = ttk.LabelFrame(outer, text="Output", style="Section.TLabelframe", padding=10)
        sec_out.pack(fill=tk.X, pady=(0, 8))
        sec_out.columnconfigure(1, weight=1)

        ttk.Label(sec_out, text="Save to:").grid(row=0, column=0, sticky=tk.W, padx=(0, 8))
        ttk.Entry(sec_out, textvariable=self.db_out_var).grid(row=0, column=1, sticky=tk.EW, padx=(0, 6))
        ttk.Button(sec_out, text="Browse...", command=self._browse_db_out_dir).grid(row=0, column=2)

        ttk.Label(sec_out, text="Format:").grid(row=1, column=0, sticky=tk.W, padx=(0, 8), pady=(10, 0))
        fmt_row = ttk.Frame(sec_out)
        fmt_row.grid(row=1, column=1, columnspan=2, sticky=tk.W, pady=(10, 0))
        ttk.Checkbutton(fmt_row, text="CSV", variable=self.fmt_csv_var).pack(side=tk.LEFT, padx=(0, 16))
        ttk.Checkbutton(fmt_row, text="JSON", variable=self.fmt_json_var).pack(side=tk.LEFT, padx=(0, 16))
        ttk.Checkbutton(fmt_row, text="TXT", variable=self.fmt_txt_var).pack(side=tk.LEFT, padx=(0, 16))
        ttk.Checkbutton(
            fmt_row, text="Raw .bin", variable=self.fmt_bin_var, command=self._toggle_all_raw_option
        ).pack(side=tk.LEFT)

        ttk.Label(sec_out, text="Options:").grid(row=2, column=0, sticky=tk.W, padx=(0, 8), pady=(8, 0))
        opt_row = ttk.Frame(sec_out)
        opt_row.grid(row=2, column=1, columnspan=2, sticky=tk.W, pady=(8, 0))
        ttk.Checkbutton(opt_row, text="Include Japanese names", variable=self.include_jp_var).pack(
            side=tk.LEFT, padx=(0, 16)
        )
        self.all_raw_chk = ttk.Checkbutton(
            opt_row, text="Include all internal hashed .bin files", variable=self.all_raw_var
        )
        self.all_raw_chk.pack(side=tk.LEFT)
        self._toggle_all_raw_option()

        # Database
        sec_tbl = ttk.LabelFrame(outer, text="Database", style="Section.TLabelframe", padding=10)
        sec_tbl.pack(fill=tk.X, pady=(0, 8))

        tbl_hdr = ttk.Frame(sec_tbl)
        tbl_hdr.pack(fill=tk.X, pady=(0, 6))
        ttk.Button(tbl_hdr, text="Select All", command=lambda: self._set_tables("all")).pack(
            side=tk.LEFT, padx=(0, 4)
        )
        ttk.Button(tbl_hdr, text="Core 9", command=lambda: self._set_tables("defaults")).pack(
            side=tk.LEFT, padx=(0, 4)
        )
        ttk.Button(tbl_hdr, text="Clear", command=lambda: self._set_tables("none")).pack(side=tk.LEFT)

        tbl_wrap = ttk.Frame(sec_tbl)
        tbl_wrap.pack(fill=tk.X)
        tbl_canvas = tk.Canvas(tbl_wrap, height=118, highlightthickness=0, borderwidth=0)
        tbl_scroll = ttk.Scrollbar(tbl_wrap, orient=tk.VERTICAL, command=tbl_canvas.yview)
        tbl_canvas.configure(yscrollcommand=tbl_scroll.set)
        tbl_scroll.pack(side=tk.RIGHT, fill=tk.Y)
        tbl_canvas.pack(side=tk.LEFT, fill=tk.X, expand=True)

        tbl_grid = ttk.Frame(tbl_canvas)
        tbl_win = tbl_canvas.create_window((0, 0), window=tbl_grid, anchor=tk.NW)
        tbl_grid.bind(
            "<Configure>",
            lambda _e: tbl_canvas.configure(scrollregion=tbl_canvas.bbox("all")),
        )
        tbl_canvas.bind(
            "<Configure>",
            lambda e: tbl_canvas.itemconfigure(tbl_win, width=e.width),
        )
        tbl_canvas.bind(
            "<MouseWheel>",
            lambda e: tbl_canvas.yview_scroll(int(-1 * (e.delta / 120)), "units"),
        )
        for col in range(3):
            tbl_grid.columnconfigure(col, weight=1)
        for idx, (key, label) in enumerate(ALL_TABLES):
            r, c = divmod(idx, 3)
            chk = ttk.Checkbutton(tbl_grid, text=label, variable=self.table_vars[key])
            chk.grid(row=r, column=c, sticky=tk.W, pady=2, padx=(0, 8))
            chk.bind(
                "<MouseWheel>",
                lambda e: tbl_canvas.yview_scroll(int(-1 * (e.delta / 120)), "units"),
            )

        # Action bar + progress + log
        action_row = ttk.Frame(outer)
        action_row.pack(fill=tk.X, pady=(2, 8))

        self.extract_btn = ttk.Button(
            action_row, text="Extract Database", style="Primary.TButton", command=self._on_extract_db
        )
        self.extract_btn.pack(side=tk.LEFT)

        self.open_out_btn = ttk.Button(
            action_row, text="Open Folder", command=self._open_last_output, state=tk.DISABLED
        )
        self.open_out_btn.pack(side=tk.LEFT, padx=(8, 0))

        self.db_status_lbl = ttk.Label(action_row, text="Ready", style="Muted.TLabel")
        self.db_status_lbl.pack(side=tk.RIGHT)

        self.progress = ttk.Progressbar(outer, mode="determinate", maximum=100)
        self.progress.pack(fill=tk.X, pady=(0, 8))

        self.db_log = scrolledtext.ScrolledText(outer, height=9, state=tk.DISABLED, font=("Consolas", 9))
        self.db_log.pack(fill=tk.BOTH, expand=True)

    def _set_tables(self, preset: str) -> None:
        for key, var in self.table_vars.items():
            if preset == "all":
                var.set(True)
            elif preset == "defaults":
                var.set(key in DEFAULT_TABLES)
            else:
                var.set(False)

    def _toggle_all_raw_option(self) -> None:
        if self.fmt_bin_var.get():
            self.all_raw_chk.configure(state=tk.NORMAL)
        else:
            self.all_raw_var.set(False)
            self.all_raw_chk.configure(state=tk.DISABLED)

    def _auto_detect_game(self) -> None:
        found = find_efootball_install()
        if found is not None:
            self.game_dir_var.set(str(found))
            self._refresh_game_status()

    def _refresh_game_status(self) -> None:
        raw = self.game_dir_var.get().strip()
        if not raw:
            self.game_status_lbl.configure(text="Select your eFootball install folder.", style="Muted.TLabel")
            return
        try:
            exe_path, cpks = validate_game_dir(Path(raw))
            cpk_names = ", ".join(p.name for p in cpks)
            exe_note = "eFootball.exe found" if exe_path else "built-in keys"
            self.game_status_lbl.configure(text=f"Found {cpk_names} ({exe_note})", style="Good.TLabel")
        except Exception:
            self.game_status_lbl.configure(
                text="Invalid folder (must contain the 'cpk' subfolder).", style="Warn.TLabel"
            )

    def _browse_game_dir(self) -> None:
        p = filedialog.askdirectory(title="Select eFootball Folder")
        if p:
            self.game_dir_var.set(p)

    def _browse_db_out_dir(self) -> None:
        p = filedialog.askdirectory(title="Select Output Folder")
        if p:
            self.db_out_var.set(p)

    def _append_db_log(self, msg: str) -> None:
        self.db_log.configure(state=tk.NORMAL)
        self.db_log.insert(tk.END, msg + "\n")
        self.db_log.see(tk.END)
        self.db_log.configure(state=tk.DISABLED)

    def _open_last_output(self) -> None:
        if self.last_output_dir and self.last_output_dir.exists():
            os.startfile(str(self.last_output_dir))

    def _on_extract_db(self) -> None:
        game_dir = self.game_dir_var.get().strip()
        out_dir = self.db_out_var.get().strip()
        if not game_dir:
            messagebox.showwarning("Missing Folder", "Select your eFootball game folder.")
            return
        if not out_dir:
            messagebox.showwarning("Missing Output", "Select an output folder.")
            return
        if not (
            self.fmt_csv_var.get()
            or self.fmt_json_var.get()
            or self.fmt_txt_var.get()
            or self.fmt_bin_var.get()
        ):
            messagebox.showwarning("No Format", "Select at least one output format.")
            return

        selected_tables = [k for k, v in self.table_vars.items() if v.get()]
        if (
            self.fmt_csv_var.get() or self.fmt_json_var.get() or self.fmt_txt_var.get()
        ) and not selected_tables:
            messagebox.showwarning("No Tables", "Select at least one table to export.")
            return

        self.extract_btn.configure(state=tk.DISABLED)
        self.open_out_btn.configure(state=tk.DISABLED)
        self.progress["value"] = 0
        self.db_status_lbl.configure(text="Working...")

        threading.Thread(
            target=self._extract_db_worker,
            args=(
                game_dir,
                out_dir,
                self.fmt_csv_var.get(),
                self.fmt_json_var.get(),
                self.fmt_txt_var.get(),
                self.fmt_bin_var.get(),
                selected_tables,
                self.include_jp_var.get(),
                self.all_raw_var.get(),
            ),
            daemon=True,
        ).start()

    def _extract_db_worker(
        self,
        game_dir: str,
        out_dir: str,
        use_csv: bool,
        use_json: bool,
        use_txt: bool,
        use_bin: bool,
        selected_tables: list[str],
        include_jp: bool,
        include_all_raw: bool,
    ) -> None:
        def on_progress(pct: int, msg: str) -> None:
            self.root.after(0, lambda: self._update_db_progress(pct, msg))

        try:
            result = extract_database(
                game_dir,
                out_dir,
                export_csv=use_csv,
                export_json=use_json,
                export_txt=use_txt,
                export_raw_bin=use_bin,
                tables=selected_tables,
                include_japanese=include_jp,
                include_all_raw_bins=include_all_raw,
                progress=on_progress,
            )
            self.last_output_dir = Path(result["output_dir"])
            counts_str = ", ".join(f"{k}: {v:,}" for k, v in result["counts"].items())
            summary = (
                f"Done ({counts_str}).\n"
                f"Saved {len(result['files_written'])} file(s) to {result['output_dir']}"
            )
            self.root.after(0, lambda: self._finish_db_extract(summary, ok=True))
        except Exception as exc:
            self.root.after(0, lambda: self._finish_db_extract(f"Error: {exc}", ok=False))

    def _update_db_progress(self, pct: int, msg: str) -> None:
        self.progress["value"] = pct
        self.db_status_lbl.configure(text=msg)
        self._append_db_log(f"[{pct:3d}%] {msg}")

    def _finish_db_extract(self, msg: str, *, ok: bool) -> None:
        self.extract_btn.configure(state=tk.NORMAL)
        self._append_db_log(msg)
        if ok:
            self.db_status_lbl.configure(text="Done")
            self.open_out_btn.configure(state=tk.NORMAL)
            messagebox.showinfo("Done", msg)
        else:
            self.db_status_lbl.configure(text="Failed")
            messagebox.showerror("Error", msg)


def main() -> None:
    _enable_high_dpi()
    root = tk.Tk()
    EFootballDatabaseDecoderApp(root)
    root.mainloop()


if __name__ == "__main__":
    main()
