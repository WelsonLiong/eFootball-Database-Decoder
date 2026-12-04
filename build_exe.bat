@echo off
setlocal
cd /d "%~dp0"

echo Building standalone eFootballDatabaseDecoder.exe...
python -m PyInstaller --noconfirm --clean --onefile --windowed ^
  --name "eFootballDatabaseDecoder" ^
  --icon "icon.ico" ^
  --add-data "icon.png;." ^
  --add-data "icon.ico;." ^
  "eFootballDatabaseDecoder_gui.pyw"

if errorlevel 1 (
  echo.
  echo Build failed. Make sure PyInstaller is installed: pip install pyinstaller
  exit /b 1
)

echo.
echo Build complete: dist\eFootballDatabaseDecoder.exe
endlocal
