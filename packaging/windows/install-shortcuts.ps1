param(
    [ValidateSet('Install', 'Uninstall')]
    [string]$Action = 'Install',
    [string]$AppName = 'suba',
    [string]$ExeName = 'suba-ui.exe',
    [string]$Description = 'suba'
)
$ErrorActionPreference = 'Stop'

# MSI sets the working directory (Directory="INSTALLDIR") to the install folder.
$installDir = $PSScriptRoot
$exePath = Join-Path $installDir $ExeName

$desktopDir = [Environment]::GetFolderPath('Desktop')
$programsDir = [Environment]::GetFolderPath('Programs')
$desktopLnk = Join-Path $desktopDir "$AppName.lnk"
$startMenuLnk = Join-Path $programsDir "$AppName.lnk"

$ws = New-Object -ComObject WScript.Shell

function Set-AppShortcut([string]$Path) {
    $s = $ws.CreateShortcut($Path)
    $s.TargetPath = $exePath
    $s.WorkingDirectory = $installDir
    $s.Description = $Description
    $s.IconLocation = "$exePath,0"
    $s.Save()
}

if ($Action -eq 'Install') {
    if (-not (Test-Path -LiteralPath $exePath)) { throw "target exe not found: $exePath" }
    New-Item -ItemType Directory -Force -Path $desktopDir, $programsDir | Out-Null
    Set-AppShortcut $desktopLnk
    Set-AppShortcut $startMenuLnk
} else {
    foreach ($p in @($desktopLnk, $startMenuLnk)) {
        if (Test-Path -LiteralPath $p) {
            Remove-Item -LiteralPath $p -Force -ErrorAction SilentlyContinue
        }
    }
}