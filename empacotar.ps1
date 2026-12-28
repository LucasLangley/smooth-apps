# Compila tudo e deixa em "dist" os programas com o nome certo, junto do instalador.
#
#   powershell -ExecutionPolicy Bypass -File empacotar.ps1                      compila
#   powershell -ExecutionPolicy Bypass -File empacotar.ps1 -Assinar <digital>   compila e assina com o seu certificado
param([string]$Assinar = '')
$ErrorActionPreference = 'Stop'
$names = [ordered]@{ files = 'Files'; photos = 'Photos'; tasks = 'Tasks'; calc = 'Calc'; notes = 'Notes'; clock = 'Clock'; snip = 'Snip'; play = 'Play'; voice = 'Voice'; paint = 'Paint'; term = 'Terminal'; sets = 'Settings'; pdf = 'PDF'; find = 'Find'; disk = 'Disk'; emoji = 'Emoji'; zones = 'Zones'; send = 'Send'; desk = 'Desk'; update = 'Update'; look = 'Look'; rename = 'Rename'; clip = 'Clip'; pass = 'Pass'; mail = 'Mail'; cal = 'Calendar'; info = 'Info'; manage = 'Manage'; reg = 'Registry'; sticky = 'Sticky'; fonts = 'Fonts'; run = 'Run'; lens = 'Lens'; color = 'Color'; keys = 'Keys'; camera = 'Camera'; todo = 'Todo'; clean = 'Clean'; bin = 'Bin'; speak = 'Speak'; scan = 'Scan'; drives = 'Drives'; store = 'Store'; board = 'Board'; games = 'Games'; resize = 'Resize'; saver = 'Saver'; mixer = 'Mixer'; remap = 'Remap'; compare = 'Compare'; people = 'People'; write = 'Write'; net = 'Net'; backup = 'Backup'; weather = 'Weather'; steps = 'Steps'; monitor = 'Monitor'; night = 'Night'; guard = 'Guard'; music = 'Music'; crew = 'Crew' }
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
# Um dos programas se chama "keys": $names.Keys seria ele, e não a lista.
foreach ($p in $names.GetEnumerator()) { Copy-Item (Join-Path $target "release\smooth-$($p.Key).exe") (Join-Path $dist "Smooth $($p.Value).exe") -Force }
Copy-Item (Join-Path $target 'release\smooth_dialog.dll') (Join-Path $dist 'Smooth Dialog.dll') -Force
Copy-Item (Join-Path $PSScriptRoot 'instalar.ps1'), (Join-Path $PSScriptRoot 'LICENSE'), (Join-Path $PSScriptRoot 'docs\licencas-de-terceiros.txt') $dist -Force
# Por último: a assinatura vale para o arquivo como ele está.
if ($Assinar) { & (Join-Path $PSScriptRoot 'assinar.ps1') -Certificado $Assinar -Pasta $dist }
Write-Host "Pronto: $dist"
