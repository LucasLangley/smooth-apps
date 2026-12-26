# Instala os programas Smooth só para você, sem pedir administrador.
#
#   powershell -ExecutionPolicy Bypass -File instalar.ps1               instala
#   powershell -ExecutionPolicy Bypass -File instalar.ps1 -SemPastas    instala, e as pastas seguem abrindo no Explorador
#   powershell -ExecutionPolicy Bypass -File instalar.ps1 -Remover      desfaz tudo
param(
    [switch]$Remover,
    [switch]$SemPastas,
    # Só para testes: outro lugar para os arquivos, para os atalhos e para o registro.
    [string]$Destino = (Join-Path $env:LOCALAPPDATA 'Programs\Smooth Apps'),
    [string]$Atalhos = (Join-Path ([Environment]::GetFolderPath('Programs')) 'Smooth Apps'),
    [string]$Chave = 'Software'
)
$ErrorActionPreference = 'Stop'
$user = [Microsoft.Win32.Registry]::CurrentUser
$classes = "$Chave\Classes"
$newWindow = "$classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}"

$apps = @(
    @{ Name = 'Smooth Files'; About = 'Gerenciador de arquivos' }
    @{ Name = 'Smooth Photos'; About = 'Visualizador de imagens'; Types = 'jpg jpeg jpe jfif png bmp dib gif tif tiff ico webp heic heif avif jxl' }
    @{ Name = 'Smooth Tasks'; About = 'Gerenciador de tarefas' }
    @{ Name = 'Smooth Calc'; About = 'Calculadora' }
    @{ Name = 'Smooth Notes'; About = 'Bloco de notas'; Types = 'txt log md ini cfg json csv' }
    @{ Name = 'Smooth Clock'; About = 'Relógio, alarme, timer e cronômetro' }
    @{ Name = 'Smooth Snip'; About = 'Captura de tela' }
    @{ Name = 'Smooth Play'; About = 'Player de música e vídeo'; Types = 'mp3 m4a aac flac wav wma ogg opus aif aiff mp4 m4v mkv avi mov wmv webm mpg mpeg m2ts 3gp flv' }
    @{ Name = 'Smooth Voice'; About = 'Gravador de voz' }
    @{ Name = 'Smooth Paint'; About = 'Desenho e edição de imagem'; Types = 'png jpg jpeg bmp' }
    @{ Name = 'Smooth Terminal'; About = 'Terminal' }
    @{ Name = 'Smooth Settings'; About = 'Configurações do Windows' }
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

$open = @(Get-Process -Name 'Smooth *' -ErrorAction SilentlyContinue | Where-Object { $_.Path -and (Split-Path $_.Path) -eq $Destino })
if ($open) {
    Write-Host "Feche antes: $((($open | ForEach-Object Name) | Sort-Object -Unique) -join ', ')"
    exit 1
}

if ($Remover) {
    Restore-Folders
    foreach ($a in $apps | Where-Object { $_.Types }) {
        Remove-Value "$Chave\RegisteredApplications" $a.Name
        $user.DeleteSubKeyTree("$classes\$($a.Name -replace ' ', '.')", $false)
    }
    $user.DeleteSubKeyTree("$Chave\Smooth Apps", $false)
    $user.DeleteSubKeyTree("$Chave\Microsoft\Windows\CurrentVersion\Uninstall\Smooth Apps", $false)
    foreach ($a in $apps) {
        Remove-Item (Join-Path $Atalhos "$($a.Name).lnk"), (Join-Path $Destino "$($a.Name).exe") -Force -ErrorAction SilentlyContinue
    }
    Remove-Item (Join-Path $Destino 'instalar.ps1') -Force -ErrorAction SilentlyContinue
    # Só some a pasta que ficou vazia.
    foreach ($dir in $Atalhos, $Destino) {
        if ((Test-Path $dir) -and -not (Get-ChildItem $dir -Force)) { Remove-Item $dir }
    }
    Update-Shell
    Write-Host 'Pronto: os programas Smooth saíram e as pastas voltaram a abrir no Explorador.'
    exit 0
}

$missing = @($apps | Where-Object { -not (Test-Path (Join-Path $PSScriptRoot "$($_.Name).exe")) } | ForEach-Object { $_.Name })
if ($missing) {
    Write-Host "Faltam nesta pasta: $($missing -join ', ')"
    exit 1
}
$null = New-Item -ItemType Directory -Force $Destino, $Atalhos
$com = New-Object -ComObject WScript.Shell
foreach ($a in $apps) {
    $exe = Join-Path $Destino "$($a.Name).exe"
    if ($PSScriptRoot -ne $Destino) { Copy-Item (Join-Path $PSScriptRoot "$($a.Name).exe") $exe -Force }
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
if ($PSScriptRoot -ne $Destino) { Copy-Item $PSCommandPath (Join-Path $Destino 'instalar.ps1') -Force }
Restore-Folders
if (-not $SemPastas) { Set-Folders (Join-Path $Destino 'Smooth Files.exe') }

$gone = "$Chave\Microsoft\Windows\CurrentVersion\Uninstall\Smooth Apps"
Set-Value $gone 'DisplayName' 'Smooth Apps'
Set-Value $gone 'DisplayVersion' '1.0.0'
Set-Value $gone 'DisplayIcon' (Join-Path $Destino 'Smooth Files.exe')
Set-Value $gone 'InstallLocation' $Destino
Set-Value $gone 'UninstallString' "powershell.exe -ExecutionPolicy Bypass -File `"$(Join-Path $Destino 'instalar.ps1')`" -Remover"
Set-Value $gone 'NoModify' 1
Set-Value $gone 'NoRepair' 1
Update-Shell
Write-Host "Pronto: $($apps.Count) programas em $Destino"
if (-not $SemPastas) { Write-Host 'Pastas e Win+E agora abrem no Smooth Files.' }
