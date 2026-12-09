param(
    [string]$RepoName = "Upscale",
    [string]$Visibility = "public",
    [string]$Version = ""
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

$GhCmd = Get-Command gh -ErrorAction SilentlyContinue
if (-not $GhCmd) {
    $GhDefault = "C:\Program Files\GitHub CLI\gh.exe"
    if (Test-Path $GhDefault) {
        $env:Path = "C:\Program Files\GitHub CLI;$env:Path"
    } else {
        throw "GitHub CLI (gh) not found. Install with: winget install --id GitHub.cli -e"
    }
}

gh auth status | Out-Null
if ($LASTEXITCODE -ne 0) {
    throw "Not logged into GitHub CLI. Run: gh auth login"
}

$Owner = (gh api user --jq .login).Trim()
if ([string]::IsNullOrWhiteSpace($Owner)) {
    throw "Failed to determine GitHub username"
}

$HasOrigin = git remote | Where-Object { $_ -eq "origin" }
$RemoteUrl = if ($HasOrigin) { (git remote get-url origin).Trim() } else { "" }
if (-not $RemoteUrl) {
    $RepoFull = "$Owner/$RepoName"
    $ErrorActionPreference = "Continue"
    gh repo view $RepoFull 2>$null | Out-Null
    $RepoExists = ($LASTEXITCODE -eq 0)
    $ErrorActionPreference = "Stop"
    if (-not $RepoExists) {
        gh repo create $RepoName "--$Visibility" --source $Root --remote origin --push
    } else {
        git remote add origin "https://github.com/$RepoFull.git"
        git push -u origin HEAD
    }
    $RemoteUrl = "https://github.com/$RepoFull"
} else {
    $RepoFull = ($RemoteUrl -replace '^https://github\.com/', '' -replace '\.git$', '' -replace '^git@github\.com:', '').Trim('/')
    git push -u origin HEAD
}

$BaseReleaseUrl = "https://github.com/$RepoFull/releases/latest/download"
powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $Root "scripts\build_release.ps1") -Version $Version -BaseReleaseUrl $BaseReleaseUrl
if ($LASTEXITCODE -ne 0) {
    throw "build_release.ps1 failed"
}

$Tag = "v$Version"
$DistRoot = Join-Path $Root "dist"
$Assets = @(
    (Join-Path $DistRoot "Upscale-Setup-$Tag.exe"),
    (Join-Path $DistRoot "Upscale-$Tag-win64-portable.zip"),
    (Join-Path $DistRoot "Upscale\upscale.exe"),
    (Join-Path $DistRoot "latest.json")
)

$ErrorActionPreference = "Continue"
gh release view $Tag --repo $RepoFull 2>$null | Out-Null
$ReleaseExists = ($LASTEXITCODE -eq 0)
$ErrorActionPreference = "Stop"
if ($ReleaseExists) {
    gh release upload $Tag @Assets --repo $RepoFull --clobber
} else {
    gh release create $Tag @Assets --repo $RepoFull --title "Upscale $Tag" --notes "Upscale $Tag release"
}

Write-Host ""
Write-Host "Published! Update Manifest URL for Upscale Settings:" -ForegroundColor Green
Write-Host "$BaseReleaseUrl/latest.json" -ForegroundColor Yellow
