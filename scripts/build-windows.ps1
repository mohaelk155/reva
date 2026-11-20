<#
  Compila Reva en Windows y genera los instaladores (.msi y setup .exe).

  Uso (PowerShell, en la carpeta del proyecto):
      .\scripts\build-windows.ps1            # compila (avisa si falta algo)
      .\scripts\build-windows.ps1 -Install   # instala lo que falte con winget y compila
      .\scripts\build-windows.ps1 -Dev       # abre la app en modo desarrollo (recarga en caliente)

  Requisitos: Rust (toolchain MSVC), Node.js 20+, Visual Studio Build Tools con C++,
  WebView2 (ya viene con Windows 10/11).
#>
param([switch]$Install, [switch]$Dev)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

function Have($cmd) { [bool](Get-Command $cmd -ErrorAction SilentlyContinue) }
function WingetInstall($id, $extra = "") {
    Write-Host "Instalando $id con winget..." -ForegroundColor Cyan
    $wargs = @("install", "--id", $id, "-e", "--accept-source-agreements", "--accept-package-agreements")
    if ($extra) { $wargs += @("--override", $extra) }
    winget @wargs
}

# Rust instalado con rustup queda en %USERPROFILE%\.cargo\bin
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"

$missing = @()
if (-not (Have "cargo")) { $missing += "Rust" }
if (-not (Have "node")) { $missing += "Node.js" }
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$hasMsvc = (Test-Path $vswhere) -and (& $vswhere -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath)
if (-not $hasMsvc) { $missing += "Visual Studio Build Tools (C++)" }

if ($missing.Count -gt 0) {
    if (-not $Install) {
        Write-Host "Falta: $($missing -join ', ')" -ForegroundColor Yellow
        Write-Host "Ejecuta: .\scripts\build-windows.ps1 -Install" -ForegroundColor Yellow
        exit 1
    }
    if ($missing -contains "Visual Studio Build Tools (C++)") {
        WingetInstall "Microsoft.VisualStudio.2022.BuildTools" "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
    }
    if ($missing -contains "Rust") {
        WingetInstall "Rustlang.Rustup"
        $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
        rustup default stable-msvc
    }
    if ($missing -contains "Node.js") {
        WingetInstall "OpenJS.NodeJS.LTS"
        $env:Path = "$env:ProgramFiles\nodejs;$env:Path"
    }
}

Write-Host "Rust:  $(cargo --version)"
Write-Host "Node:  $(node --version)"

Write-Host "`n[1/3] Dependencias de la interfaz..." -ForegroundColor Cyan
npm --prefix ui ci --no-audit --no-fund
if ($LASTEXITCODE -ne 0) { throw "npm ci falló" }

$tauri = Join-Path $root "ui\node_modules\.bin\tauri.cmd"
Push-Location (Join-Path $root "apps\desktop")
try {
    if ($Dev) {
        & $tauri dev
        exit $LASTEXITCODE
    }
    Write-Host "`n[2/3] Tests del núcleo..." -ForegroundColor Cyan
    Push-Location $root
    cargo test --release -q
    if ($LASTEXITCODE -ne 0) { throw "los tests fallaron" }
    Pop-Location

    Write-Host "`n[3/3] Compilando la app y los instaladores (la primera vez tarda varios minutos)..." -ForegroundColor Cyan
    & $tauri build
    if ($LASTEXITCODE -ne 0) { throw "tauri build falló" }
} finally {
    Pop-Location
}

Write-Host "`nListo. Instaladores:" -ForegroundColor Green
Get-ChildItem (Join-Path $root "target\release\bundle") -Recurse -Include *.msi, *setup.exe | ForEach-Object { "  $($_.FullName)" }
Write-Host "App sin instalar: $(Join-Path $root 'target\release\reva-desktop.exe')"
Write-Host "CLI:              $(Join-Path $root 'target\release\reva.exe')"
