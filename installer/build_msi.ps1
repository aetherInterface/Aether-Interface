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
    notes        = "Aether Interface Pro v${ver} (iOS 26 / macOS 26 Tahoe · Mega Update): Centro de Control 3.5 con silencio rápido de micrófono y brillo hardware DDC/CI + Night Shift, Dynamic Island 6.0 (visualizador de 22 barras, controles en píldora, cronómetro con vueltas, Pomodoro, selector de plan de energía y estante con Quick Look), Mission Control 2.5 (Cuartos 2×2, Dividir 50/50, Maximizar y filtro en vivo), Snap Zones con 11 zonas incluyendo Cuartos 1/4, Quick Look 2.5 (resaltado de código, zoom de imágenes y galería), Spotlight 5.5 (portapapeles fijado, constantes pi/tau/e, unix/epoch, slug, lorem y planes de energía), Siri 4.0 con hasta 3 comandos encadenados, Bloqueo iOS 26 con 3 complicaciones y controles por teclado, Tray Capsule 3.0 con filtro al teclear, Esquinas Activas configurables, Menús Contextuales 2.0 a 240 Hz y 150+ tests automatizados (~11-12 MB RAM)."
}
$manifest | ConvertTo-Json -Depth 4 | Set-Content -Path (Join-Path $distDir 'version.json') -Encoding UTF8

$kb = [math]::Round((Get-Item $msiOut).Length / 1KB, 0)
Write-Host ""
Write-Host "MSI_OK: $msiOut ($kb KB)" -ForegroundColor Green
Write-Host "SHA256: $hash" -ForegroundColor Green
Write-Host "Archivos listos en: $distDir"
