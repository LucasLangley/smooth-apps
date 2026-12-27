# Instala os programas Smooth só para você, sem pedir administrador.
#
#   powershell -ExecutionPolicy Bypass -File instalar.ps1               instala
#   powershell -ExecutionPolicy Bypass -File instalar.ps1 -SemPastas    instala, e as pastas seguem abrindo no Explorador
#   powershell -ExecutionPolicy Bypass -File instalar.ps1 -ComJanela    e as janelas de abrir e salvar dos outros programas passam a ser o Smooth Files
#   powershell -ExecutionPolicy Bypass -File instalar.ps1 -SemJanela    essas janelas voltam a ser as do Windows
#   powershell -ExecutionPolicy Bypass -File instalar.ps1 -Remover      desfaz tudo
#
# O Smooth Update usa -Atualizar: espera ele fechar, troca os programas, mantém as escolhas de antes e o abre de novo.
param(
    [switch]$Remover,
    [switch]$SemPastas,
    [switch]$ComJanela,
    [switch]$SemJanela,
    [switch]$Atualizar,
    [int]$Espera = 0,
    [string]$Reabrir = '',
    # Só para testes: outro lugar para os arquivos, para os atalhos e para o registro.
    [string]$Destino = (Join-Path $env:LOCALAPPDATA 'Programs\Smooth Apps'),
    [string]$Atalhos = (Join-Path ([Environment]::GetFolderPath('Programs')) 'Smooth Apps'),
    [string]$Chave = 'Software'
)
$ErrorActionPreference = 'Stop'
$user = [Microsoft.Win32.Registry]::CurrentUser
$classes = "$Chave\Classes"
$newWindow = "$classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}"

# As janelas comuns de abrir e de salvar.
$dialogs = '{DC1C5A9C-E88A-4dde-A5A1-60F82A20AEF7}', '{C0B4E2F3-BA21-4773-8DBA-335EC946EB8B}'
$dll = 'Smooth Dialog.dll'

$apps = @(
    @{ Name = 'Smooth Files'; About = 'Gerenciador de arquivos' }
    @{ Name = 'Smooth Photos'; About = 'Visualizador de imagens'; Types = 'jpg jpeg jpe jfif png bmp dib gif tif tiff ico webp heic heif avif jxl' }
    @{ Name = 'Smooth Tasks'; About = 'Gerenciador de tarefas' }
    @{ Name = 'Smooth Calc'; About = 'Calculadora' }
    @{ Name = 'Smooth Notes'; About = 'Bloco de notas'; Types = 'txt log md ini cfg json csv' }
    @{ Name = 'Smooth Clock'; About = 'Relógio, alarme, timer e cronômetro' }
    @{ Name = 'Smooth Snip'; About = 'Captura de tela' }
    @{ Name = 'Smooth Play'; About = 'Player de música e vídeo'; Types = 'mp3 m4a aac flac wav wma ogg opus aif aiff mp4 m4v mkv avi mov wmv webm mpg mpeg m2ts 3gp flv' }
    @{ Name = 'Smooth Clip'; About = 'Corta e junta vídeos' }
    @{ Name = 'Smooth Voice'; About = 'Gravador de voz' }
    @{ Name = 'Smooth Paint'; About = 'Desenho e edição de imagem'; Types = 'png jpg jpeg bmp' }
    @{ Name = 'Smooth Terminal'; About = 'Terminal' }
    @{ Name = 'Smooth Settings'; About = 'Configurações do Windows' }
    @{ Name = 'Smooth PDF'; About = 'Leitor de PDF'; Types = 'pdf' }
    @{ Name = 'Smooth Find'; About = 'Busca de arquivos no computador todo' }
    @{ Name = 'Smooth Disk'; About = 'O que ocupa espaço no disco' }
    @{ Name = 'Smooth Emoji'; About = 'Emojis e símbolos' }
    @{ Name = 'Smooth Zones'; About = 'Janelas arrumadas em zonas' }
    @{ Name = 'Smooth Send'; About = 'Troca arquivos com o celular pelo Wi-Fi' }
    @{ Name = 'Smooth Pass'; About = 'Cofre de senhas' }
    @{ Name = 'Smooth Mail'; About = 'E-mail' }
    @{ Name = 'Smooth Calendar'; About = 'Calendário' }
    @{ Name = 'Smooth Desk'; About = 'Área de trabalho' }
    @{ Name = 'Smooth Rename'; About = 'Renomear vários de uma vez'; Quiet = $true }
    @{ Name = 'Smooth Look'; About = 'Prévia com a barra de espaço'; Quiet = $true }
    @{ Name = 'Smooth Update'; About = 'Atualiza os programas Smooth' }
)

# CreateSubKey abre a chave que já existe; New-Item -Force apagaria o que outros programas puseram nela.
function Set-Value([string]$path, [string]$name, $value) {
    $k = $user.CreateSubKey($path)
    try { $k.SetValue($name, $value) } finally { $k.Dispose() }
}
function Get-Value([string]$path, [string]$name) {
    $k = $user.OpenSubKey($path)
    if ($null -eq $k) { return $null }
    try { $k.GetValue($name) } finally { $k.Dispose() }
}
function Remove-Value([string]$path, [string]$name) {
    $k = $user.OpenSubKey($path, $true)
    if ($null -eq $k) { return }
    try { $k.DeleteValue($name, $false) } finally { $k.Dispose() }
}
function Remove-Empty([string]$path) {
    $k = $user.OpenSubKey($path)
    if ($null -eq $k) { return }
    $empty = $k.SubKeyCount -eq 0 -and $k.ValueCount -eq 0
    $k.Dispose()
    if ($empty) { $user.DeleteSubKey($path, $false) }
}
function Update-Shell {
    Add-Type -Namespace SmoothApps -Name Shell -MemberDefinition '[DllImport("shell32.dll")] public static extern void SHChangeNotify(int e, uint f, System.IntPtr a, System.IntPtr b);'
    [SmoothApps.Shell]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
}

# Pastas, discos e Win+E voltam para o Explorador, com o que havia antes.
function Restore-Folders {
    foreach ($kind in 'Directory', 'Drive') {
        $shell = "$classes\$kind\shell"
        $command = [string](Get-Value "$shell\open\command" '')
        # Se outro programa tomou o lugar depois, ele fica.
        if ($command -like '*\Smooth Files.exe"*') {
            $user.DeleteSubKeyTree("$shell\open", $false)
            $before = Get-Value "$Chave\Smooth Apps\Antes" $kind
            if ($before) { Set-Value $shell '' $before } else { Remove-Value $shell '' }
        }
    }
    if ([string](Get-Value "$newWindow\shell\OpenNewWindow\command" '') -like '*\Smooth Files.exe"*') {
        $user.DeleteSubKeyTree("$newWindow\shell\OpenNewWindow", $false)
        Remove-Empty "$newWindow\shell"
        Remove-Empty $newWindow
    }
}
function Set-Folders([string]$exe) {
    foreach ($kind in 'Directory', 'Drive') {
        $shell = "$classes\$kind\shell"
        $before = Get-Value $shell ''
        if ($before) { Set-Value "$Chave\Smooth Apps\Antes" $kind $before }
        Set-Value "$shell\open" '' 'Abrir no Smooth Files'
        Set-Value "$shell\open" 'Icon' "`"$exe`""
        Set-Value "$shell\open\command" '' "`"$exe`" `"%1`""
        Set-Value $shell '' 'open'
    }
    Set-Value "$newWindow\shell\OpenNewWindow\command" '' "`"$exe`""
    Set-Value "$newWindow\shell\OpenNewWindow\command" 'DelegateExecute' ''
}

function Test-Dialog { [string](Get-Value "$classes\CLSID\$($dialogs[0])\InprocServer32" '') -like "*\$dll" }
function Restore-Dialog {
    foreach ($id in $dialogs) {
        if ([string](Get-Value "$classes\CLSID\$id\InprocServer32" '') -like "*\$dll") {
            $user.DeleteSubKeyTree("$classes\CLSID\$id\InprocServer32", $false)
            Remove-Empty "$classes\CLSID\$id"
        }
    }
}
function Set-Dialog([string]$path) {
    foreach ($id in $dialogs) {
        Set-Value "$classes\CLSID\$id\InprocServer32" '' $path
        Set-Value "$classes\CLSID\$id\InprocServer32" 'ThreadingModel' 'Apartment'
    }
}
# Um programa aberto pode estar usando a biblioteca: ela sai do caminho e é apagada na próxima vez.
function Clear-Dialog {
    Get-ChildItem $Destino -Filter 'Smooth Dialog*.velha' -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
    $old = Join-Path $Destino $dll
    if (-not (Test-Path $old)) { return }
    Remove-Item $old -Force -ErrorAction SilentlyContinue
    if (Test-Path $old) { Move-Item $old (Join-Path $Destino "Smooth Dialog $(Get-Date -Format yyyyMMddHHmmss).velha") }
}

# Se algo falhar no meio, os programas de antes voltam e o Smooth Update conta o que houve.
$bak = Join-Path $env:LOCALAPPDATA 'Smooth Update\antes'
function Open-Again([string]$how, [string]$text) {
    $exe = Join-Path $Destino 'Smooth Update.exe'
    if (Test-Path $exe) { Start-Process $exe -ArgumentList $how, "`"$($text -replace '["\r\n]', ' ')`"" }
    foreach ($n in $Reabrir -split ',' | Where-Object { $_ }) {
        $p = Join-Path $Destino "$n.exe"
        try { if (Test-Path $p) { Start-Process $p -ArgumentList '--fundo' } } catch {}
    }
}
$changed = $false
trap {
    if (-not $Atualizar) { break }
    $why = $_.Exception.Message
    if ($changed) { foreach ($f in Get-ChildItem $bak) { try { Copy-Item $f.FullName $Destino -Force } catch {} } }
    Open-Again '--falhou' $why
    exit 1
}
if ($Atualizar -and $Espera) { Wait-Process -Id $Espera -Timeout 60 -ErrorAction SilentlyContinue }

$open = @(Get-Process -Name 'Smooth *' -ErrorAction SilentlyContinue | Where-Object { $_.Path -and (Split-Path $_.Path) -eq $Destino })
if ($open -and $Atualizar) { throw "Ainda estão abertos: $((($open | ForEach-Object Name) | Sort-Object -Unique) -join ', ')" }
if ($open) {
    Write-Host "Feche antes: $((($open | ForEach-Object Name) | Sort-Object -Unique) -join ', ')"
    if ($open | Where-Object Name -eq 'Smooth Zones') { Write-Host 'O Smooth Zones sai pelo botão direito no ícone dele, perto do relógio.' }
    if ($open | Where-Object Name -eq 'Smooth Desk') { Write-Host 'O Smooth Desk sai pelo botão direito num espaço vazio da área de trabalho, em "Voltar para a área do Windows".' }
    exit 1
}

if ($Remover) {
    Restore-Folders
    Restore-Dialog
    Clear-Dialog
    foreach ($a in $apps | Where-Object { $_.Types }) {
        Remove-Value "$Chave\RegisteredApplications" $a.Name
        $user.DeleteSubKeyTree("$classes\$($a.Name -replace ' ', '.')", $false)
    }
    $user.DeleteSubKeyTree("$Chave\Smooth Apps", $false)
    $user.DeleteSubKeyTree("$Chave\Microsoft\Windows\CurrentVersion\Uninstall\Smooth Apps", $false)
    foreach ($a in $apps) {
        # Quem abria junto com o Windows deixa de abrir.
        if ([string](Get-Value "$Chave\Microsoft\Windows\CurrentVersion\Run" $a.Name) -like "*$Destino\*") { Remove-Value "$Chave\Microsoft\Windows\CurrentVersion\Run" $a.Name }
        Remove-Item (Join-Path $Atalhos "$($a.Name).lnk"), (Join-Path $Destino "$($a.Name).exe") -Force -ErrorAction SilentlyContinue
    }
    Remove-Item (Join-Path $Destino 'instalar.ps1') -Force -ErrorAction SilentlyContinue
    # Só some a pasta que ficou vazia.
    foreach ($dir in $Atalhos, $Destino) {
        if ((Test-Path $dir) -and -not (Get-ChildItem $dir -Force)) { Remove-Item $dir }
    }
    Update-Shell
    Write-Host 'Pronto: os programas Smooth saíram e as pastas voltaram a abrir no Explorador.'
    if (Get-ChildItem $Destino -Filter '*.velha' -ErrorAction SilentlyContinue) { Write-Host "Sobrou em $Destino um arquivo que outro programa ainda usa; pode apagar a pasta depois de reiniciar." }
    exit 0
}

$missing = @($apps | Where-Object { -not (Test-Path (Join-Path $PSScriptRoot "$($_.Name).exe")) } | ForEach-Object { $_.Name })
if ($missing -and $Atualizar) { throw "O pacote veio sem: $($missing -join ', ')" }
if ($missing) {
    Write-Host "Faltam nesta pasta: $($missing -join ', ')"
    exit 1
}
if ($Atualizar) {
    # Quem deixou as pastas com o Explorador continua com ele.
    $SemPastas = [string](Get-Value "$classes\Directory\shell\open\command" '') -notlike '*\Smooth Files.exe"*'
    if (Test-Path $bak) { Remove-Item $bak -Recurse -Force }
    $null = New-Item -ItemType Directory -Force $bak
    Copy-Item (Join-Path $Destino 'Smooth *.exe'), (Join-Path $Destino 'instalar.ps1') $bak -Force
    $changed = $true
}
$null = New-Item -ItemType Directory -Force $Destino, $Atalhos
$com = New-Object -ComObject WScript.Shell
foreach ($a in $apps) {
    $exe = Join-Path $Destino "$($a.Name).exe"
    if ($PSScriptRoot -ne $Destino) { Copy-Item (Join-Path $PSScriptRoot "$($a.Name).exe") $exe -Force }
    # Quem só trabalha para os outros não aparece no menu Iniciar.
    if ($a.Quiet) { continue }
    $link = $com.CreateShortcut((Join-Path $Atalhos "$($a.Name).lnk"))
    $link.TargetPath = $exe
    $link.Description = $a.About
    $link.Save()
    if ($a.Types) {
        # Aparecem em "Programas padrão"; quem escolhe é a pessoa.
        $id = $a.Name -replace ' ', '.'
        Set-Value "$classes\$id" '' $a.About
        Set-Value "$classes\$id\DefaultIcon" '' "`"$exe`",0"
        Set-Value "$classes\$id\shell\open\command" '' "`"$exe`" `"%1`""
        $can = "$Chave\Smooth Apps\$($a.Name)\Capabilities"
        Set-Value $can 'ApplicationName' $a.Name
        Set-Value $can 'ApplicationDescription' $a.About
        foreach ($t in $a.Types -split ' ') { Set-Value "$can\FileAssociations" ".$t" $id }
        Set-Value "$Chave\RegisteredApplications" $a.Name $can
    }
}
# Quem já usava continua usando, a não ser que peça para sair.
$dialog = ($ComJanela -or (Test-Dialog)) -and -not $SemJanela
if ($PSScriptRoot -ne $Destino -and (Test-Path (Join-Path $PSScriptRoot $dll))) {
    Clear-Dialog
    Copy-Item (Join-Path $PSScriptRoot $dll) (Join-Path $Destino $dll) -Force
}
Restore-Dialog
if ($dialog -and (Test-Path (Join-Path $Destino $dll))) { Set-Dialog (Join-Path $Destino $dll) }
if ($PSScriptRoot -ne $Destino) { Copy-Item $PSCommandPath (Join-Path $Destino 'instalar.ps1') -Force }
Restore-Folders
if (-not $SemPastas) { Set-Folders (Join-Path $Destino 'Smooth Files.exe') }

$gone = "$Chave\Microsoft\Windows\CurrentVersion\Uninstall\Smooth Apps"
Set-Value $gone 'DisplayName' 'Smooth Apps'
Set-Value $gone 'DisplayVersion' '1.3.0'
Set-Value $gone 'DisplayIcon' (Join-Path $Destino 'Smooth Files.exe')
Set-Value $gone 'InstallLocation' $Destino
Set-Value $gone 'UninstallString' "powershell.exe -ExecutionPolicy Bypass -File `"$(Join-Path $Destino 'instalar.ps1')`" -Remover"
Set-Value $gone 'NoModify' 1
Set-Value $gone 'NoRepair' 1
Update-Shell
Write-Host "Pronto: $($apps.Count) programas em $Destino"
if (-not $SemPastas) { Write-Host 'Pastas e Win+E agora abrem no Smooth Files.' }
if (Test-Dialog) { Write-Host 'As janelas de abrir e salvar dos outros programas agora são o Smooth Files.' }
if ($Atualizar) {
    Remove-Item $bak -Recurse -Force -ErrorAction SilentlyContinue
    Open-Again '--pronto' '1.3.0'
}
