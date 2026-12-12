param(
    [string]$Name = "suba-dev-windows-x64",
    [string]$ProfileDir = "target/release-quick"
)

$ErrorActionPreference = "Stop"
$out = "dist/$Name"
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory -Force $out | Out-Null

Copy-Item "$ProfileDir/suba.exe" $out
if (Test-Path "$ProfileDir/suba-ui.exe") {
    Copy-Item "$ProfileDir/suba-ui.exe" $out
    Write-Host "packaged suba-ui.exe"
} else {
    Write-Host "suba-ui.exe not built, packaging CLI only"
}

Copy-Item README.md, LICENSE, CHANGELOG.md, THIRD_PARTY_NOTICES.md $out
Copy-Item recipes, presets $out -Recurse

$zip = "dist/$Name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path "$out/*" -DestinationPath $zip -Force

$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
"$hash  $Name.zip" | Set-Content "$zip.sha256"
Write-Host "packaged $zip ($hash)"

# Smoke the packaged binary: a zip that cannot start is worse than no release.
$verify = "dist/_verify-$Name"
Expand-Archive $zip -DestinationPath $verify -Force
& "$verify/suba.exe" --version
if ($LASTEXITCODE -ne 0) { throw "packaged suba.exe failed to start" }
if (-not (Test-Path "$verify/suba-ui.exe")) { throw "packaged zip is missing suba-ui.exe" }
$vi = [System.Diagnostics.FileVersionInfo]::GetVersionInfo("$verify/suba-ui.exe")
Write-Host "suba-ui.exe: $($vi.ProductName) $($vi.FileVersion) $($vi.FileDescription)"
if ($vi.ProductName -ne "suba") { throw "suba-ui.exe is missing version resources" }
Remove-Item $verify -Recurse -Force
Write-Host "verified packaged suba.exe and suba-ui.exe"
