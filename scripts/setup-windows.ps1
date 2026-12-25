$ErrorActionPreference = "Stop"

$ProjectRoot = Split-Path -Parent $PSScriptRoot
$LibsDir = Join-Path $ProjectRoot "libs"
$TempDir = Join-Path $env:TEMP "rusttube-mpv-dl"

New-Item -ItemType Directory -Force -Path $LibsDir | Out-Null
New-Item -ItemType Directory -Force -Path $TempDir | Out-Null

Write-Host "=== Vérification de yt-dlp ===" -ForegroundColor Cyan
if (Get-Command yt-dlp -ErrorAction SilentlyContinue) {
    $ytdlpVer = & yt-dlp --version
    Write-Host "yt-dlp détecté : $ytdlpVer" -ForegroundColor Green
} else {
    Write-Host "yt-dlp non trouvé. Installation via winget..." -ForegroundColor Yellow
    winget install --id yt-dlp.yt-dlp --source winget --accept-package-agreements --accept-source-agreements --silent
}

Write-Host "=== Téléchargement de libmpv-2.dll ===" -ForegroundColor Cyan
$DllTarget = Join-Path $LibsDir "libmpv-2.dll"
if (Test-Path $DllTarget) {
    Write-Host "libmpv-2.dll déjà présent dans $DllTarget" -ForegroundColor Green
    exit 0
}

$Release = Invoke-RestMethod -Uri "https://api.github.com/repos/zhongfly/mpv-winbuild/releases/latest" -Headers @{ "User-Agent" = "rusttube-setup" }
$Asset = $Release.assets | Where-Object { $_.name -match "^mpv-dev-x86_64-\d+.*\.7z$" } | Select-Object -First 1
if (-not $Asset) {
    $Asset = $Release.assets | Where-Object { $_.name -match "^mpv-dev-x86_64-v3-\d+.*\.7z$" } | Select-Object -First 1
}
if (-not $Asset) {
    throw "Impossible de trouver une archive mpv-dev-x86_64 dans la dernière release."
}

$ArchivePath = Join-Path $TempDir $Asset.name
Write-Host "Téléchargement : $($Asset.name)"
Invoke-WebRequest -Uri $Asset.browser_download_url -OutFile $ArchivePath

$ExtractDir = Join-Path $TempDir "extracted"
New-Item -ItemType Directory -Force -Path $ExtractDir | Out-Null

Write-Host "Extraction de libmpv-2.dll..."
try {
    & tar -xf $ArchivePath -C $ExtractDir
} catch {
    $SevenZip = (Get-Command 7z -ErrorAction SilentlyContinue).Source
    if (-not $SevenZip -and (Test-Path "C:\Program Files\7-Zip\7z.exe")) {
        $SevenZip = "C:\Program Files\7-Zip\7z.exe"
    }
    if (-not $SevenZip) {
        throw "Impossible d'extraire le .7z avec tar et 7-Zip est introuvable. Installez 7-Zip : winget install 7zip.7zip"
    }
    & $SevenZip x $ArchivePath "-o$ExtractDir" -y | Out-Null
}

$FoundDll = Get-ChildItem -Path $ExtractDir -Recurse -Filter "libmpv-2.dll" | Select-Object -First 1
if (-not $FoundDll) {
    throw "libmpv-2.dll introuvable dans l'archive extraite."
}

Copy-Item -Path $FoundDll.FullName -Destination $DllTarget -Force
Write-Host "libmpv-2.dll installé dans $DllTarget" -ForegroundColor Green

Remove-Item -Path $TempDir -Recurse -Force -ErrorAction SilentlyContinue
Write-Host "=== Configuration terminée ===" -ForegroundColor Cyan
