# Builds Tack and installs it for the current user: the exe in %LOCALAPPDATA%\Programs\Tack,
# a Desktop and a Start menu shortcut. No admin rights needed. Notes stay in %APPDATA%\Tack.
#   powershell -ExecutionPolicy Bypass -File install.ps1
#   powershell -ExecutionPolicy Bypass -File install.ps1 -Uninstall
param([switch]$Uninstall)
$ErrorActionPreference = "Stop"

$dest = Join-Path $env:LOCALAPPDATA "Programs\Tack"
$exe = Join-Path $dest "tack.exe"
$links = @(
    (Join-Path ([Environment]::GetFolderPath("Desktop")) "Tack.lnk"),
    (Join-Path ([Environment]::GetFolderPath("Programs")) "Tack.lnk")
)
$runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"

# A running copy holds the exe open. Tack saves within a second of every change, so stopping it
# loses nothing.
Get-Process -Name tack -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Stop-Process
Start-Sleep -Milliseconds 300

if ($Uninstall) {
    $links | Where-Object { Test-Path $_ } | Remove-Item
    if ((Get-ItemProperty $runKey -ErrorAction SilentlyContinue).Tack) { Remove-ItemProperty $runKey -Name Tack }
    if (Test-Path $dest) { Remove-Item -Recurse $dest }
    "Tack removed. Your notes are still in $env:APPDATA\Tack."
    exit
}

Push-Location $PSScriptRoot
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    # .cargo\config.toml pins the gnullvm target, which puts the build under its own folder.
    $built = Get-Item "target\x86_64-pc-windows-gnullvm\release\tack.exe"
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Force $dest | Out-Null
Copy-Item $built.FullName $exe -Force
$ico = Join-Path $dest "tack.ico"
& $exe --icon $ico | Out-Null
# The release exe is a GUI app, so PowerShell doesn't wait for it on its own.
for ($i = 0; $i -lt 50 -and -not (Test-Path $ico); $i++) { Start-Sleep -Milliseconds 100 }

$shell = New-Object -ComObject WScript.Shell
foreach ($path in $links) {
    $l = $shell.CreateShortcut($path)
    $l.TargetPath = $exe
    $l.WorkingDirectory = $dest
    $l.IconLocation = "$ico,0"
    $l.Description = "Sticky notes"
    $l.Save()
}

Start-Process $exe
"Installed to $dest, with shortcuts on the Desktop and in the Start menu. Tack is running."
"Start with Windows is in the tray icon's menu."
