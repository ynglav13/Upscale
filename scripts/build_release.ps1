param(
    [string]$Version = "",
    [string]$BaseReleaseUrl = "https://github.com/OWNER/Upscale/releases/latest/download",
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

if ([string]::IsNullOrWhiteSpace($Version)) {
    $cargoToml = Get-Content (Join-Path $Root "Cargo.toml") -Raw
    if ($cargoToml -match 'version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    } else {
        $Version = "0.1.0"
    }
}

Stop-Process -Name upscale -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 400

if (-not $SkipBuild) {
    if ($BaseReleaseUrl -and $BaseReleaseUrl -notmatch 'OWNER') {
        $env:UPSCALE_UPDATE_MANIFEST_URL = "$BaseReleaseUrl/latest.json"
    }
    Write-Host "Building release binary..." -ForegroundColor Cyan
    cargo build --release
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build --release failed"
    }
}

$ReleaseCandidates = @(
    (Join-Path $Root "target\x86_64-pc-windows-gnullvm\release"),
    (Join-Path $Root "target\x86_64-pc-windows-msvc\release"),
    (Join-Path $Root "target\release")
)
$ReleaseDir = $ReleaseCandidates | Where-Object { Test-Path (Join-Path $_ "upscale.exe") } | Select-Object -First 1
if (-not $ReleaseDir) {
    throw "upscale.exe not found in target release directories"
}
$DistRoot = Join-Path $Root "dist"
$StageDir = Join-Path $DistRoot "Upscale"

if (Test-Path $StageDir) {
    Remove-Item $StageDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

$TopFiles = @(
    "upscale.exe",
    "obs-ffmpeg-mux.exe",
    "obs-nvenc-test.exe"
)
foreach ($f in $TopFiles) {
    $src = Join-Path $ReleaseDir $f
    if (Test-Path $src) {
        Copy-Item $src -Destination $StageDir -Force
    }
}

Get-ChildItem $ReleaseDir -Filter "*.dll" -File | ForEach-Object {
    Copy-Item $_.FullName -Destination $StageDir -Force
}

foreach ($dirName in @("obs-plugins", "data")) {
    $srcDir = Join-Path $ReleaseDir $dirName
    if (Test-Path $srcDir) {
        Copy-Item $srcDir -Destination (Join-Path $StageDir $dirName) -Recurse -Force
    }
}

foreach ($pluginName in @("obs-filters", "obs-outputs", "rtmp-services")) {
    $PluginDll = "C:\Program Files\obs-studio\obs-plugins\64bit\$pluginName.dll"
    if (Test-Path $PluginDll) {
        $Plugins64Dst = Join-Path $StageDir "obs-plugins\64bit"
        New-Item -ItemType Directory -Force -Path $Plugins64Dst | Out-Null
        Copy-Item $PluginDll -Destination $Plugins64Dst -Force
    }
    $PluginData = "C:\Program Files\obs-studio\data\obs-plugins\$pluginName"
    if (Test-Path $PluginData) {
        $PluginDataDst = Join-Path $StageDir "data\obs-plugins\$pluginName"
        New-Item -ItemType Directory -Force -Path $PluginDataDst | Out-Null
        Copy-Item (Join-Path $PluginData "*") -Destination $PluginDataDst -Recurse -Force
    }
}

$PortableZip = Join-Path $DistRoot "Upscale-v$Version-win64-portable.zip"
if (Test-Path $PortableZip) {
    Remove-Item $PortableZip -Force
}
Write-Host "Creating portable ZIP: $PortableZip" -ForegroundColor Cyan
Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $PortableZip -CompressionLevel Optimal

$IsccCandidates = @(
    "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
    "C:\Program Files\Inno Setup 6\ISCC.exe",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
)
$Iscc = $IsccCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $Iscc) {
    $cmd = Get-Command iscc -ErrorAction SilentlyContinue
    if ($cmd) { $Iscc = $cmd.Source }
}

$SetupExe = Join-Path $DistRoot "Upscale-Setup-v$Version.exe"
if ($Iscc) {
    Write-Host "Building Inno Setup installer: $SetupExe" -ForegroundColor Cyan
    & $Iscc "/DMyAppVersion=$Version" (Join-Path $Root "installer\upscale.iss")
    if ($LASTEXITCODE -ne 0) {
        throw "ISCC.exe failed"
    }
} else {
    Write-Warning "Inno Setup 6 (ISCC.exe) not found. Skipping Setup .exe build."
}

$ExeHash = (Get-FileHash (Join-Path $StageDir "upscale.exe") -Algorithm SHA256).Hash.ToLower()
$SetupHash = if (Test-Path $SetupExe) { (Get-FileHash $SetupExe -Algorithm SHA256).Hash.ToLower() } else { "" }

# Force full silent Setup installer on v0.10.4 so existing users on <= v0.10.3 automatically receive rtmp-services.dll.
$UseQuickExe = ($Version -ne "0.10.4")
$Manifest = [ordered]@{
    version = $Version
    setup_url = "$BaseReleaseUrl/Upscale-Setup-v$Version.exe"
    setup_sha256 = $SetupHash
    exe_url = if ($UseQuickExe) { "$BaseReleaseUrl/upscale.exe" } else { "" }
    exe_sha256 = if ($UseQuickExe) { $ExeHash } else { "" }
    notes = "Upscale v$Version release"
} | ConvertTo-Json -Depth 4

$ManifestPath = Join-Path $DistRoot "latest.json"
[System.IO.File]::WriteAllText($ManifestPath, $Manifest, [System.Text.UTF8Encoding]::new($false))

Write-Host ""
Write-Host "Release artifacts ready in ${DistRoot}:" -ForegroundColor Green
Get-ChildItem $DistRoot -File | Select-Object Name, Length, LastWriteTime | Format-Table -AutoSize
