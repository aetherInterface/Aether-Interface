$ErrorActionPreference = 'Stop'
$legacyCode = '{02354FBE-7274-4C50-8278-898AB5F1CAF1}'
$legacyHash = 'f77cc8fc01cdb98ebe627c0961ff22b57d0448d807b202edb4014f1e9f2d0c83'
$legacyUrl = 'https://github.com/aetherInterface/Aether-Interface/releases/download/v2.0.0/AetherInterface-2.0.0-x64.msi'

function Prepare-LegacySource {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class AetherMsi {
    [DllImport("msi.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    public static extern int MsiQueryProductStateW(string code);
    [DllImport("msi.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    public static extern uint MsiSourceListAddSourceExW(string code, string sid, int context, uint options, string source, uint index);
}
'@
    if ([AetherMsi]::MsiQueryProductStateW($legacyCode) -ne 5) { return }
    $installer = New-Object -ComObject WindowsInstaller.Installer
    $cached = $installer.ProductInfo($legacyCode, 'LocalPackage')
    if ($cached -and (Test-Path -LiteralPath $cached -PathType Leaf)) { return }

    # Keep the original source available for subsequent Windows Installer operations.
    $dir = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'AetherInterface\InstallerCache\2.0.0'
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $package = Join-Path $dir 'AetherInterface-2.0.0-x64.msi'
    $valid = (Test-Path -LiteralPath $package -PathType Leaf) -and
        ((Get-FileHash -LiteralPath $package -Algorithm SHA256).Hash -eq $legacyHash)
    if (!$valid) {
        $partial = Join-Path $dir ([Guid]::NewGuid().ToString() + '.tmp')
        try {
            [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
            Invoke-WebRequest -UseBasicParsing -Uri $legacyUrl -OutFile $partial -TimeoutSec 120
            if ((Get-FileHash -LiteralPath $partial -Algorithm SHA256).Hash -ne $legacyHash) {
                throw 'Legacy installer hash mismatch.'
            }
            Move-Item -LiteralPath $partial -Destination $package -Force
        } finally {
            Remove-Item -LiteralPath $partial -Force -ErrorAction SilentlyContinue
        }
    }
    # Windows Installer source types: network = 1, product = 0.
    # Aether 2.0.0 was installed per user; do not modify machine-wide products.
    $result = [AetherMsi]::MsiSourceListAddSourceExW($legacyCode, $null, 2, 1, ($dir + '\'), 1)
    if ($result -ne 0) { throw "Cannot register legacy installation source ($result)." }
}

try {
    Wait-Process -Id ([int]$env:AETHER_PID) -ErrorAction SilentlyContinue
    Prepare-LegacySource
    $p = Start-Process msiexec.exe -ArgumentList @('/i', ('"' + $env:AETHER_MSI + '"'), '/passive', '/norestart') -Wait -PassThru
    if ($p.ExitCode -ne 0 -and $p.ExitCode -ne 3010) {
        throw "Windows Installer returned $($p.ExitCode)."
    }
} catch {
    $message = 'La actualizacion no se completo. Comprueba la conexion y el instalador anterior de Aether. Puedes volver a intentarlo desde Ajustes.'
    try { (New-Object -ComObject WScript.Shell).Popup($message, 0, 'Aether Interface Pro', 48) | Out-Null } catch {}
} finally {
    if (Test-Path -LiteralPath $env:AETHER_EXE -PathType Leaf) {
        try { Start-Process -FilePath $env:AETHER_EXE } catch {}
    }
    Remove-Item -LiteralPath $env:AETHER_MSI -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $PSCommandPath -ErrorAction SilentlyContinue
}
