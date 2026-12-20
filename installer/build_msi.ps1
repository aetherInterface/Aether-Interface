$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

Write-Host '============================================================' -ForegroundColor Cyan
Write-Host '  Aether Interface Pro - Compilador de Instalador .MSI' -ForegroundColor Cyan
Write-Host '============================================================' -ForegroundColor Cyan

$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

# 1. Leer version exacta desde [package] en Cargo.toml
$cargoRaw = Get-Content -Path (Join-Path $root 'Cargo.toml') -Raw
$m = [regex]::Match($cargoRaw, '(?m)^version\s*=\s*"([^"]+)"')
$ver = if ($m.Success) { $m.Groups[1].Value } else { '1.0.0' }
Write-Host "[1/4] Version detectada en Cargo.toml: v$ver"

# 2. Compilar binario release optimizado
Write-Host '[2/4] Compilando binario release (Rust + Direct2D)...'
& cargo build --release
if ($LASTEXITCODE -ne 0) {
    throw 'Fallo la compilacion de Cargo.'
}

# 3. Empaquetar instalador .msi con WiX Toolset 3.14 portable
$candle = Join-Path $root 'tools\wix\candle.exe'
$light  = Join-Path $root 'tools\wix\light.exe'
if (-not (Test-Path $candle) -or -not (Test-Path $light)) {
    throw "No se encuentra WiX Toolset en tools\wix\"
}

$distDir = Join-Path $root 'dist'
New-Item -ItemType Directory -Path $distDir -Force | Out-Null
$wixobj = Join-Path $distDir 'AetherInterface.wixobj'
$msiOut = Join-Path $distDir "AetherInterface-$ver-x64.msi"
$wxs    = Join-Path $root 'installer\AetherInterface.wxs'

Write-Host "[3/4] Empaquetando dist\AetherInterface-$ver-x64.msi..."
& $candle -nologo -arch x64 "-dProductVersion=$ver" -out $wixobj $wxs
if ($LASTEXITCODE -ne 0) { throw 'Fallo candle.exe' }

& $light -nologo -ext WixUIExtension -cultures:en-us -spdb -sice:ICE61 -sice:ICE91 -out $msiOut $wixobj
if ($LASTEXITCODE -ne 0) { throw 'Fallo light.exe' }
Remove-Item $wixobj -Force -ErrorAction SilentlyContinue

# 4. Calcular SHA-256 y generar dist\version.json listo para publicar
Write-Host '[4/4] Calculando SHA-256 y generando dist\version.json...'
$hash = (Get-FileHash -Path $msiOut -Algorithm SHA256).Hash.ToLower()
$shaFile = "$msiOut.sha256"
Set-Content -Path $shaFile -Value "$hash  AetherInterface-$ver-x64.msi" -Encoding Ascii

$manifest = [ordered]@{
    version      = $ver
    msi_url      = "https://github.com/aetherInterface/Aether-Interface/releases/download/v$ver/AetherInterface-$ver-x64.msi"
    sha256       = $hash
    published_at = (Get-Date).ToString('yyyy-MM-dd')
    notes        = "Aether Interface Pro v${ver}: 8 fondos nativos 4K UHD (3840x2160) ray-traced de estudio, rediseño completo Apple Studio de Ajustes con controles glass, Widgets iPhone arrastrables a TODAS las pantallas y Bloqueo iPhone multi-monitor ultra-fluido 240 Hz por GPU."
}
$manifest | ConvertTo-Json -Depth 4 | Set-Content -Path (Join-Path $distDir 'version.json') -Encoding UTF8

$kb = [math]::Round((Get-Item $msiOut).Length / 1KB, 0)
Write-Host ""
Write-Host "MSI_OK: $msiOut ($kb KB)" -ForegroundColor Green
Write-Host "SHA256: $hash" -ForegroundColor Green
Write-Host "Archivos listos en: $distDir"
