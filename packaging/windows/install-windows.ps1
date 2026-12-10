param(
    [string]$InstallDir = "$env:LOCALAPPDATA\Programs\XConversion",
    [switch]$Uninstall
)

$ErrorActionPreference = "Stop"

if ($Uninstall) {
    Write-Host "[XConversion] Removendo integracao do Windows..." -ForegroundColor Yellow
    $cli = Join-Path $InstallDir "xconversion-cli.exe"
    if (Test-Path $cli) {
        & $cli uninstall-menu
    }
    Get-AppxPackage -Name "XConversion.ShellExtension" -ErrorAction SilentlyContinue | Remove-AppxPackage -ErrorAction SilentlyContinue
    Write-Host "[XConversion] Integracao removida." -ForegroundColor Green
    exit 0
}

Write-Host "[XConversion] Instalando em $InstallDir ..." -ForegroundColor White
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
foreach ($bin in @("xconversion.exe", "xconversion-cli.exe", "xconversion_shell.dll", "AppxManifest.xml")) {
    $src = Join-Path $ScriptDir $bin
    if (Test-Path $src) {
        Copy-Item -Force $src (Join-Path $InstallDir $bin)
    }
}

# Create minimal black PNG placeholders if Assets not bundled (required by Sparse AppxManifest)
$assetsDir = Join-Path $InstallDir "Assets"
New-Item -ItemType Directory -Force -Path $assetsDir | Out-Null
$blackPngBase64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="
$pngBytes = [Convert]::FromBase64String($blackPngBase64)
foreach ($img in @("StoreLogo.png", "Square150x150Logo.png", "Square44x44Logo.png")) {
    $dst = Join-Path $assetsDir $img
    if (-not (Test-Path $dst)) {
        [IO.File]::WriteAllBytes($dst, $pngBytes)
    }
}

$exe = Join-Path $InstallDir "xconversion.exe"
$cli = Join-Path $InstallDir "xconversion-cli.exe"
& $cli install-menu --exe $exe

# Try registering Windows 11 Modern Top-Level Context Menu via Sparse Package (works in Developer Mode)
$manifest = Join-Path $InstallDir "AppxManifest.xml"
if ((Test-Path $manifest) -and (Test-Path (Join-Path $InstallDir "xconversion_shell.dll"))) {
    try {
        Add-AppxPackage -Register $manifest -ExternalLocation $InstallDir -ErrorAction Stop
        Write-Host "[XConversion] Menu moderno do Windows 11 (primeiro nivel) registrado com sucesso!" -ForegroundColor Green
    } catch {
        Write-Host "[XConversion] Menu classico ativo! (Nota: para ativar no topo do menu moderno do Windows 11 sem certificado da Store, ative o 'Modo de Desenvolvedor' no Windows e rode este script novamente.)" -ForegroundColor Yellow
    }
}

Write-Host "`n[XConversion] Pronto! Clique com o botao direito em qualquer video ou audio." -ForegroundColor Cyan
