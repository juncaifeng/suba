param(
    [string]$Name = "suba-dev-windows-x64",
    [string]$ProfileDir = "target/release-quick",
    [switch]$SmokeInstall
)

$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "../..")).Path
Set-Location $repoRoot

$cargoToml = Get-Content (Join-Path $repoRoot "Cargo.toml") -Raw
if ($cargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw "cannot read workspace version from Cargo.toml" }
$version = $Matches[1]

function Find-WixTool([string]$ToolName) {
    $cmd = Get-Command "$ToolName.exe" -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $default = "${env:ProgramFiles(x86)}\WiX Toolset v3.11\bin\$ToolName.exe"
    if (Test-Path -LiteralPath $default) { return $default }
    return $null
}

$candle = Find-WixTool "candle"
if (-not $candle) {
    Write-Host "WiX 3.11 not found, installing via Chocolatey..."
    choco install wixtoolset --version=3.11.2 -y --no-progress
    if ($LASTEXITCODE -ne 0) { throw "choco install wixtoolset failed" }
    $candle = Find-WixTool "candle"
}
if (-not $candle) {
    $found = Get-ChildItem -Path "${env:ProgramFiles(x86)}", $env:ChocolateyInstall -Filter "candle.exe" -Recurse -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($found) { $candle = $found.FullName }
}
if (-not $candle) { throw "candle.exe not found after WiX install" }
$light = Join-Path (Split-Path $candle -Parent) "light.exe"
if (-not (Test-Path -LiteralPath $light)) { throw "light.exe not found next to candle.exe" }
Write-Host "Using candle: $candle"

# Isolated staging directory so MSI packaging never changes the zip stage.
$stage = Join-Path $repoRoot "dist/_msi-stage"
if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
New-Item -ItemType Directory -Force $stage | Out-Null

foreach ($exe in @("suba.exe", "suba-ui.exe")) {
    $src = Join-Path $repoRoot (Join-Path $ProfileDir $exe)
    if (-not (Test-Path -LiteralPath $src)) { throw "missing binary for MSI: $src" }
    Copy-Item -LiteralPath $src -Destination $stage
}
foreach ($doc in @("README.md", "LICENSE", "CHANGELOG.md", "THIRD_PARTY_NOTICES.md")) {
    $src = Join-Path $repoRoot $doc
    if (Test-Path -LiteralPath $src) { Copy-Item -LiteralPath $src -Destination $stage }
}
foreach ($dir in @("recipes", "presets")) {
    Copy-Item -LiteralPath (Join-Path $repoRoot $dir) -Destination $stage -Recurse
}

function Get-StableGuid([string]$Key) {
    $md5 = [System.Security.Cryptography.MD5]::Create()
    try {
        $bytes = $md5.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($Key))
        return (New-Object Guid (,$bytes)).ToString().ToUpperInvariant()
    } finally {
        $md5.Dispose()
    }
}
function Get-MsiId([string]$Prefix, [string]$Key) {
    $md5 = [System.Security.Cryptography.MD5]::Create()
    try {
        $hash = ([System.BitConverter]::ToString($md5.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($Key)))).Replace("-", "").ToLowerInvariant().Substring(0, 16)
    } finally {
        $md5.Dispose()
    }
    $safe = ($Key -replace '[^A-Za-z0-9_]', '_')
    if ($safe.Length -gt 36) { $safe = $safe.Substring(0, 36) }
    return "${Prefix}_${hash}_$safe"
}
function Escape-Xml([string]$Text) { return [System.Security.SecurityElement]::Escape($Text) }

$sb = New-Object System.Text.StringBuilder
[void]$sb.AppendLine('<?xml version="1.0" encoding="UTF-8"?>')
[void]$sb.AppendLine('<Wix xmlns="http://schemas.microsoft.com/wix/2006/wi">')
[void]$sb.AppendLine('  <Fragment>')
[void]$sb.AppendLine('    <ComponentGroup Id="BundleExtras">')

$rootFiles = Get-ChildItem -LiteralPath $stage -File | Where-Object { $_.Extension -ne '.exe' }
foreach ($f in $rootFiles) {
    $key = "root/" + $f.Name
    $line = '      <Component Id="{0}" Guid="{1}" Directory="INSTALLDIR" Win64="yes"><File Id="{2}" Source="{3}" KeyPath="yes" /></Component>' -f (Get-MsiId "C" $key), (Get-StableGuid $key), (Get-MsiId "F" $key), (Escape-Xml $f.FullName)
    [void]$sb.AppendLine($line)
}

foreach ($sub in @("recipes", "presets")) {
    $dirId = if ($sub -eq "recipes") { "RecipesDir" } else { "PresetsDir" }
    $files = Get-ChildItem -LiteralPath (Join-Path $stage $sub) -File -Recurse
    foreach ($f in $files) {
        $rel = $f.FullName.Substring($stage.Length + 1).Replace('\', '/')
        $key = "sub/" + $rel
        $line = '      <Component Id="{0}" Guid="{1}" Directory="{2}" Win64="yes"><File Id="{3}" Source="{4}" KeyPath="yes" /></Component>' -f (Get-MsiId "C" $key), (Get-StableGuid $key), $dirId, (Get-MsiId "F" $key), (Escape-Xml $f.FullName)
        [void]$sb.AppendLine($line)
    }
}

[void]$sb.AppendLine('    </ComponentGroup>')
[void]$sb.AppendLine('  </Fragment>')
[void]$sb.AppendLine('</Wix>')

$buildDir = Join-Path $repoRoot "dist/_msi-build"
if (Test-Path -LiteralPath $buildDir) { Remove-Item -LiteralPath $buildDir -Recurse -Force }
New-Item -ItemType Directory -Force $buildDir | Out-Null
$extraWxs = Join-Path $buildDir "extra.wxs"
Set-Content -LiteralPath $extraWxs -Value $sb.ToString() -Encoding utf8

$iconPath = Join-Path $repoRoot "crates/suba-ui/assets/icon.ico"
$scriptPath = Join-Path $repoRoot "packaging/windows/install-shortcuts.ps1"
$mainWxs = Join-Path $repoRoot "packaging/windows/suba.wxs"

& $candle -nologo -arch x64 `
    "-dProductVersion=$version" `
    "-dStageDir=$stage" `
    "-dScriptPath=$scriptPath" `
    "-dIconPath=$iconPath" `
    -out "$buildDir\" `
    $mainWxs $extraWxs
if ($LASTEXITCODE -ne 0) { throw "candle failed with exit code $LASTEXITCODE" }

$msiPath = Join-Path $repoRoot "dist/$Name.msi"
if (Test-Path -LiteralPath $msiPath) { Remove-Item -LiteralPath $msiPath -Force }
& $light -nologo -ext WixUIExtension -pdbout (Join-Path $buildDir "$Name.wixpdb") -out $msiPath (Join-Path $buildDir "suba.wixobj") (Join-Path $buildDir "extra.wixobj")
if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $msiPath)) { throw "light failed with exit code $LASTEXITCODE" }

$hash = (Get-FileHash $msiPath -Algorithm SHA256).Hash.ToLower()
"$hash  $Name.msi" | Set-Content "$msiPath.sha256" -Encoding ascii
Write-Host "packaged $msiPath ($hash)"

if ($SmokeInstall) {
    $smokeDir = Join-Path $repoRoot "dist/_msi-smoke-install"
    if (Test-Path -LiteralPath $smokeDir) { Remove-Item -LiteralPath $smokeDir -Recurse -Force }
    $installLog = Join-Path $buildDir "msi-install.log"
    $uninstallLog = Join-Path $buildDir "msi-uninstall.log"

    Write-Host "Smoke: silent install MSI..."
    $p = Start-Process -FilePath "msiexec.exe" -ArgumentList @("/i", "`"$msiPath`"", "/qn", "/norestart", "INSTALLDIR=`"$smokeDir`"", "/L*v", "`"$installLog`"") -Wait -PassThru
    if ($p.ExitCode -ne 0) {
        Get-Content $installLog -Tail 80 | ForEach-Object { Write-Host $_ }
        throw "MSI silent install failed with exit code $($p.ExitCode)"
    }

    try {
        foreach ($rel in @("suba.exe", "suba-ui.exe", "install-shortcuts.ps1", "recipes\anthropic-news.json", "recipes\kimi-news.json", "presets\ai-labs.json", "presets\ai-industry.json")) {
            $fp = Join-Path $smokeDir $rel
            if (-not (Test-Path -LiteralPath $fp)) { throw "MSI smoke: missing installed file $fp" }
        }
        $verOut = (& (Join-Path $smokeDir "suba.exe") --version | Out-String).Trim()
        Write-Host "MSI smoke installed CLI: $verOut"
        if ($verOut -notmatch [regex]::Escape($version)) { throw "MSI smoke: version mismatch: $verOut" }

        $ws = New-Object -ComObject WScript.Shell
        $desktopLnk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'suba.lnk'
        $startMenuLnk = Join-Path ([Environment]::GetFolderPath('Programs')) 'suba.lnk'
        foreach ($lnk in @($desktopLnk, $startMenuLnk)) {
            if (-not (Test-Path -LiteralPath $lnk)) { throw "MSI smoke: shortcut missing: $lnk" }
            $target = $ws.CreateShortcut($lnk).TargetPath
            Write-Host "MSI smoke shortcut $lnk -> $target"
            if ($target -ne (Join-Path $smokeDir "suba-ui.exe")) { throw "MSI smoke: shortcut target mismatch: $target" }
        }
    } finally {
        Write-Host "Smoke: silent uninstall MSI..."
        $u = Start-Process -FilePath "msiexec.exe" -ArgumentList @("/x", "`"$msiPath`"", "/qn", "/norestart", "/L*v", "`"$uninstallLog`"") -Wait -PassThru
        if ($u.ExitCode -ne 0) {
            Get-Content $uninstallLog -Tail 80 | ForEach-Object { Write-Host $_ }
            throw "MSI silent uninstall failed with exit code $($u.ExitCode)"
        }
    }

    foreach ($rel in @("suba.exe", "suba-ui.exe")) {
        if (Test-Path -LiteralPath (Join-Path $smokeDir $rel)) { throw "MSI smoke: file still present after uninstall: $rel" }
    }
    foreach ($lnk in @((Join-Path ([Environment]::GetFolderPath('Desktop')) 'suba.lnk'), (Join-Path ([Environment]::GetFolderPath('Programs')) 'suba.lnk'))) {
        if (Test-Path -LiteralPath $lnk) { throw "MSI smoke: shortcut still present after uninstall: $lnk" }
    }
    Write-Host "MSI smoke install/uninstall/shortcuts all passed."
}