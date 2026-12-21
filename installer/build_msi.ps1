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

# 2. Compilar binario release optimizado + motor local offline "Oye Siri" (aether-siri.exe)
Write-Host '[2/4] Compilando binario release (Rust + Direct2D) y motor de voz aether-siri.exe...'
& cargo build --release
if ($LASTEXITCODE -ne 0) {
    throw 'Fallo la compilacion de Cargo.'
}

$csc = 'C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$speechDll = Get-ChildItem 'C:\Windows\Microsoft.NET\assembly\GAC_MSIL\System.Speech' -Recurse -Filter 'System.Speech.dll' -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty FullName
if (-not $speechDll) {
    $speechDll = 'C:\Program Files (x86)\Reference Assemblies\Microsoft\Framework\.NETFramework\v4.8\System.Speech.dll'
}
$siriSrc = Join-Path $root 'siri_engine\AetherSiri.cs'
$siriOut = Join-Path $root 'target\release\aether-siri.exe'
& $csc /nologo /optimize+ /platform:x64 /target:exe "/reference:$speechDll" "/out:$siriOut" $siriSrc
if ($LASTEXITCODE -ne 0) {
    throw 'Fallo la compilacion de aether-siri.exe.'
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
    notes        = "Aether Interface Pro v${ver}: Arreglo definitivo para Wallpaper Engine y fondos animados — opacidad nativa LWA_ALPHA=0 en SHELLDLL_DefView (mismo método oficial de Wallpaper Engine, sin SW_HIDE ni SetWindowRgn en SysListView32), ventanas ocultas de Mission Control y Lock Screen reducidas a 1x1 fuera de pantalla para no disparar la pausa fullscreen de Wallpaper Engine, margen de seguridad de 1px en SPI_SETWORKAREA para que ventanas maximizadas no detengan fondos animados, reanudación automática (-control play) al iniciar si Wallpaper Engine está activo, y catálogo completo de todas las apps UWP/Microsoft Store/NVIDIA en Launchpad."
}
$manifest | ConvertTo-Json -Depth 4 | Set-Content -Path (Join-Path $distDir 'version.json') -Encoding UTF8

$kb = [math]::Round((Get-Item $msiOut).Length / 1KB, 0)
Write-Host ""
Write-Host "MSI_OK: $msiOut ($kb KB)" -ForegroundColor Green
Write-Host "SHA256: $hash" -ForegroundColor Green
Write-Host "Archivos listos en: $distDir"
