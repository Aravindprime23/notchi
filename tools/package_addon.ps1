# Empaqueta Notchi como complemento de Rusty Files (D141, D150).
#
# Lo usa el workflow de release (.github/workflows/release.yml) en el CI
# público, una vez por procesador, y se puede lanzar en local para probar
# (PowerShell, desde la raíz del repositorio):
#     powershell -NoProfile -File tools/package_addon.ps1 -Repo <usuario>/<repositorio> [-Target aarch64-pc-windows-msvc] [-NoBuild]
#
# Deja en dist\:
#   - notchi-<versión>-<x64|arm64>.zip: notchi.exe en la raíz (Rusty Files
#     busca "<id>.exe") y LICENSE.txt.
#   - notchi-256.png: el icono de la entrada (se sube a la release).
#   - addons-entry.json: la entrada para addons.json de gelenmedya/rustyfiles,
#     con un archivo por cada zip de esta versión que haya en dist\ (URL de la
#     release v<versión> de -Repo, SHA-256 y tamaño).
#
# La versión sale de Cargo.toml y tiene que ser X.Y.Z sin sufijo: Rusty Files
# compara solo las tres primeras partes numéricas (un "-beta.2" no cuenta).

param(
    [Parameter(Mandatory = $true)][string]$Repo,
    [ValidateSet('x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc')][string]$Target = 'x86_64-pc-windows-msvc',
    # Usar el exe ya compilado (el CI compila en su propio paso).
    [switch]$NoBuild,
    # Solo el icono y la entrada, con los zips que ya hay en dist\ (el último
    # paso del CI, que no vuelve a empaquetar nada).
    [switch]$EntryOnly
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path 'Cargo.toml' -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
if ($version -notmatch '^\d+\.\d+\.\d+$') {
    throw "La versión de Cargo.toml ($version) tiene que ser X.Y.Z: Rusty Files no distingue los sufijos"
}
if ($Repo -notmatch '^[\w.-]+/[\w.-]+$') { throw "-Repo tiene que ser <usuario>/<repositorio> ($Repo)" }
$arch = if ($Target -like 'aarch64*') { 'arm64' } else { 'x64' }

$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null
if (-not $EntryOnly) {
if (-not $NoBuild) {
    # Un notchi.exe en marcha bloquea el enlazado ("Acceso denegado").
    Get-Process notchi -ErrorAction SilentlyContinue | Stop-Process -Force
    cargo build -p notchi --release --locked --target $Target
    if ($LASTEXITCODE -ne 0) { throw 'cargo build falló' }
}
$exe = Join-Path $root "target\$Target\release\notchi.exe"
if (-not (Test-Path $exe)) { throw "No está $exe" }

$stage = Join-Path $dist "stage-$version-$arch"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item $exe $stage
Copy-Item 'LICENSE' (Join-Path $stage 'LICENSE.txt')

$zipName = "notchi-$version-$arch.zip"
$zip = Join-Path $dist $zipName
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -CompressionLevel Optimal
Remove-Item -Recurse -Force $stage
}

# El icono de la lista: la imagen mayor de notchi.ico. La de 256 px va dentro
# como PNG, y System.Drawing no sabe convertirla: se copian sus bytes tal cual.
$icoBytes = [System.IO.File]::ReadAllBytes((Join-Path $root 'app\res\notchi.ico'))
$count = [BitConverter]::ToUInt16($icoBytes, 4)
$best = -1; $bestW = -1
for ($i = 0; $i -lt $count; $i++) {
    $w = $icoBytes[6 + 16 * $i]; if ($w -eq 0) { $w = 256 }
    if ($w -gt $bestW) { $bestW = $w; $best = $i }
}
$len = [BitConverter]::ToUInt32($icoBytes, 6 + 16 * $best + 8)
$off = [BitConverter]::ToUInt32($icoBytes, 6 + 16 * $best + 12)
$png = New-Object byte[] $len
[Array]::Copy($icoBytes, $off, $png, 0, $len)
$isPng = $png[0] -eq 0x89 -and $png[1] -eq 0x50 -and $png[2] -eq 0x4E -and $png[3] -eq 0x47
if ($isPng) {
    [System.IO.File]::WriteAllBytes((Join-Path $dist 'notchi-256.png'), $png)
} else {
    Add-Type -AssemblyName System.Drawing
    $ico = New-Object System.Drawing.Icon((Join-Path $root 'app\res\notchi.ico'), $bestW, $bestW)
    $bmp = $ico.ToBitmap()
    $bmp.Save((Join-Path $dist 'notchi-256.png'), [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose(); $ico.Dispose()
}

# Un archivo por zip de esta versión en dist\ (el CI junta los dos aquí).
$files = [ordered]@{}
foreach ($a in 'x64', 'arm64') {
    $z = Join-Path $dist "notchi-$version-$a.zip"
    if (Test-Path $z) {
        $files[$a] = [ordered]@{
            url    = "https://github.com/$Repo/releases/download/v$version/notchi-$version-$a.zip"
            sha256 = (Get-FileHash $z -Algorithm SHA256).Hash.ToLower()
            size   = (Get-Item $z).Length
        }
    }
}

$entry = [ordered]@{
    id           = 'notchi'
    name         = 'Notchi'
    version      = $version
    license      = 'MIT'
    by           = 'community'
    author       = ($Repo -split '/')[0]
    source       = "https://github.com/$Repo"
    files        = $files
    # Lo que Rusty Files le pasa antes de borrarlo, si acepta el campo
    # (D151): quita el valor de la clave Run que apunta a su carpeta.
    uninstall    = '--uninstall'
    icon         = "https://github.com/$Repo/releases/download/v$version/notchi-256.png"
    summary      = 'A living notch at the top of the screen: music and video with lyrics, clipboard history, Pomodoro, to-dos, a shelf for files and system HUDs'
    description  = 'A notch at the top edge of the screen that opens when you hover it. Music shows the cover, controls, volume and synced lyrics, looked up on LRCLIB only when you open them. A video, also one in the browser, shows its thumbnail, 10 seconds back and forward and a button that brings its window to the front. The clipboard history keeps the text you copy, with pins; copies that password managers mark as private are never recorded, and it stays in memory unless you choose to keep it. There is a Pomodoro timer, a water reminder, to-dos with a month planner, a shelf where you drop files to carry them, the battery of your wireless devices, and HUDs for volume, brightness, Caps Lock and keyboard language. It hides while a program is full screen. Frost and Liquid glass styles, or one that follows rustyfiles'' own backdrop and accent. It draws nothing while nothing moves: 0 % CPU at rest. Nothing else leaves the PC. In English and Spanish, with the language and light or dark look of rustyfiles (or of Windows); both can be changed in its Settings.'
    usage        = 'Install it, then Open it. The first time it asks, on the notch, whether to start with Windows; nothing is set until you answer. Hover the top edge of the screen; the wheel or the dots change pages. Open again (or run notchi.exe --settings) for Settings; notchi.exe --quit closes it. Pressing Open after an update replaces the running version. It never updates itself: rustyfiles does. Settings and data are in %APPDATA%\Notchi.'
}
$json = $entry | ConvertTo-Json -Depth 5
[System.IO.File]::WriteAllText((Join-Path $dist 'addons-entry.json'), $json, (New-Object System.Text.UTF8Encoding($false)))

foreach ($a in $files.Keys) {
    Write-Output "notchi-$version-$a.zip  SHA-256 $($files[$a].sha256)  $($files[$a].size) bytes"
}
Write-Output (Join-Path $dist 'addons-entry.json')
