$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$out = Join-Path $root 'dist\Aether-source.zip'
git -C $root archive --format=zip --output=$out HEAD
if ($LASTEXITCODE -ne 0) { throw 'No se pudo crear el archivo' }
Write-Host "Archivo de la última revisión creado en $out"
