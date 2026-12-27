# Compila tudo e deixa em "dist" os programas com o nome certo, junto do instalador.
$ErrorActionPreference = 'Stop'
$names = [ordered]@{ files = 'Files'; photos = 'Photos'; tasks = 'Tasks'; calc = 'Calc'; notes = 'Notes'; clock = 'Clock'; snip = 'Snip'; play = 'Play'; voice = 'Voice'; paint = 'Paint'; term = 'Terminal'; sets = 'Settings'; pdf = 'PDF'; find = 'Find'; disk = 'Disk'; emoji = 'Emoji'; zones = 'Zones'; send = 'Send'; desk = 'Desk'; update = 'Update'; look = 'Look'; rename = 'Rename'; clip = 'Clip'; pass = 'Pass'; mail = 'Mail'; cal = 'Calendar' }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot 'target' }
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
# Sem isto, o nome de quem compila fica escrito dentro dos programas.
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$cargo=cargo$([char]0x1f)--remap-path-prefix=$PSScriptRoot=src"
Push-Location $PSScriptRoot
try {
    cargo build --release --workspace
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
} finally {
    Pop-Location
    Remove-Item Env:\CARGO_ENCODED_RUSTFLAGS
}
$dist = Join-Path $PSScriptRoot 'dist'
$null = New-Item -ItemType Directory -Force $dist
foreach ($k in $names.Keys) { Copy-Item (Join-Path $target "release\smooth-$k.exe") (Join-Path $dist "Smooth $($names[$k]).exe") -Force }
Copy-Item (Join-Path $target 'release\smooth_dialog.dll') (Join-Path $dist 'Smooth Dialog.dll') -Force
Copy-Item (Join-Path $PSScriptRoot 'instalar.ps1'), (Join-Path $PSScriptRoot 'LICENSE'), (Join-Path $PSScriptRoot 'docs\licencas-de-terceiros.txt') $dist -Force
Write-Host "Pronto: $dist"
