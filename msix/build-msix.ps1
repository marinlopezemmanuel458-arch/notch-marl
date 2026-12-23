# Empaqueta Notch Pill como MSIX.
#
# Uso:
#   .\msix\build-msix.ps1 -Install -Launch        # registro "suelto" para desarrollo (requiere modo desarrollador)
#   .\msix\build-msix.ps1 -Pack                   # genera target\msix\NotchPill.msix
#   .\msix\build-msix.ps1 -Pack -Sign -CertThumbprint <huella>   # firma el .msix
#   .\msix\build-msix.ps1 -Pack -Install          # instala el .msix (requiere firma de confianza)
param(
    [switch]$Pack,
    [switch]$Sign,
    [string]$CertThumbprint = "",
    [switch]$Install,
    [switch]$Launch
)

$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$sdkBin = "C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64"
$manifest = Join-Path $PSScriptRoot "AppxManifest.xml"
$assets = Join-Path $PSScriptRoot "Assets"

Push-Location $root
try {
    $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
    Write-Host ">> Compilando release..."
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build falló" }

    if ($Pack) {
        $stage = Join-Path $root "target\msix\NotchPill"
        if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
        New-Item -ItemType Directory -Path $stage -Force | Out-Null
        Copy-Item "target\release\notch-marl.exe" $stage
        Copy-Item $manifest $stage
        Copy-Item $assets $stage -Recurse

        $makeappx = Join-Path $sdkBin "makeappx.exe"
        if (-not (Test-Path $makeappx)) {
            $cmd = Get-Command makeappx.exe -ErrorAction SilentlyContinue
            if (-not $cmd) { throw "makeappx.exe no encontrado (instala el Windows SDK)" }
            $makeappx = $cmd.Source
        }
        $msix = Join-Path $root "target\msix\NotchPill.msix"
        Write-Host ">> Empaquetando..."
        & $makeappx pack /d $stage /p $msix /o
        if ($LASTEXITCODE -ne 0) { throw "makeappx falló" }
        Write-Host ">> MSIX: $msix"

        if ($Sign) {
            if (-not $CertThumbprint) { throw "Indica -CertThumbprint para firmar" }
            $signtool = Join-Path $sdkBin "signtool.exe"
            if (-not (Test-Path $signtool)) {
                $cmd = Get-Command signtool.exe -ErrorAction SilentlyContinue
                if (-not $cmd) { throw "signtool.exe no encontrado" }
                $signtool = $cmd.Source
            }
            & $signtool sign /fd SHA256 /sha1 $CertThumbprint $msix
            if ($LASTEXITCODE -ne 0) { throw "signtool falló" }
            Write-Host ">> Firmado"
        }
    }

    if ($Install) {
        $msix = Join-Path $root "target\msix\NotchPill.msix"
        if ($Pack -and (Test-Path $msix)) {
            Write-Host ">> Instalando MSIX..."
            Add-AppxPackage -Path $msix
        } else {
            Write-Host ">> Registrando paquete suelto desde target\release (modo desarrollador)..."
            Copy-Item $manifest "target\release" -Force
            Copy-Item $assets "target\release" -Recurse -Force
            Add-AppxPackage -Register "target\release\AppxManifest.xml"
        }
        Write-Host ">> Instalado"
    }

    if ($Launch) {
        $pkg = Get-AppxPackage -Name "NotchPill" | Select-Object -First 1
        if (-not $pkg) { throw "El paquete no está instalado (usa -Install)" }
        $aumid = "$($pkg.PackageFamilyName)!NotchPill"
        Write-Host ">> Iniciando $aumid"
        Start-Process "shell:AppsFolder\$aumid"
    }
}
finally {
    Pop-Location
}
