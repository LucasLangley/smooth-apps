# Instala os programas Smooth só para você, sem pedir administrador.
#
#   powershell -ExecutionPolicy Bypass -File instalar.ps1               instala
#   powershell -ExecutionPolicy Bypass -File instalar.ps1 -SemPastas    instala, e as pastas seguem abrindo no Explorador
#   powershell -ExecutionPolicy Bypass -File instalar.ps1 -ComJanela    e as janelas de abrir e salvar dos outros programas passam a ser o Smooth Files
#   powershell -ExecutionPolicy Bypass -File instalar.ps1 -SemJanela    essas janelas voltam a ser as do Windows
#   powershell -ExecutionPolicy Bypass -File instalar.ps1 -SemMenus     "Editar no Bloco de Notas", "Abrir no Terminal" e parecidos seguem com os da Microsoft
#   powershell -ExecutionPolicy Bypass -File instalar.ps1 -Remover      desfaz tudo
#
# O Smooth Update usa -Atualizar: espera ele fechar, troca os programas, mantém as escolhas de antes e o abre de novo.
param(
    [switch]$Remover,
    [switch]$SemPastas,
    [switch]$ComJanela,
    [switch]$SemJanela,
    [switch]$SemMenus,
    [switch]$Atualizar,
    [int]$Espera = 0,
    [string]$Reabrir = '',
    # Só para testes: outro lugar para os arquivos, para os atalhos e para o registro.
    [string]$Destino = (Join-Path $env:LOCALAPPDATA 'Programs\Smooth Apps'),
    [string]$Atalhos = (Join-Path ([Environment]::GetFolderPath('Programs')) 'Smooth Apps'),
    [string]$Chave = 'Software'
)
$ErrorActionPreference = 'Stop'
# Na língua do Windows, como os programas.
$lang = if ($env:SMOOTH_APPS_LANG) { $env:SMOOTH_APPS_LANG } else { (Get-UICulture).Name }
function Say([string]$pt, [string]$en) { if ($lang -like 'pt*') { $pt } else { $en } }
$user = [Microsoft.Win32.Registry]::CurrentUser
$classes = "$Chave\Classes"
$newWindow = "$classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}"

# As janelas comuns de abrir e de salvar.
$dialogs = '{DC1C5A9C-E88A-4dde-A5A1-60F82A20AEF7}', '{C0B4E2F3-BA21-4773-8DBA-335EC946EB8B}'
$dll = 'Smooth Dialog.dll'

$apps = @(
    @{ Name = 'Smooth Files'; About = (Say 'Gerenciador de arquivos' 'File manager') }
    @{ Name = 'Smooth Photos'; About = (Say 'Visualizador de imagens' 'Image viewer'); Types = 'jpg jpeg jpe jfif png bmp dib gif tif tiff ico webp heic heif avif jxl' }
    @{ Name = 'Smooth Tasks'; About = (Say 'Gerenciador de tarefas' 'Task manager') }
    @{ Name = 'Smooth Calc'; About = (Say 'Calculadora' 'Calculator') }
    @{ Name = 'Smooth Notes'; About = (Say 'Bloco de notas' 'Notepad'); Types = 'txt log md ini cfg json csv' }
    @{ Name = 'Smooth Clock'; About = (Say 'Relógio, alarme, timer e cronômetro' 'Clock, alarm, timer and stopwatch') }
    @{ Name = 'Smooth Snip'; About = (Say 'Captura de tela' 'Screenshots') }
    @{ Name = 'Smooth Play'; About = (Say 'Player de música e vídeo' 'Music and video player'); Types = 'mp3 m4a aac flac wav wma ogg opus aif aiff mp4 m4v mkv avi mov wmv webm mpg mpeg m2ts 3gp flv' }
    @{ Name = 'Smooth Clip'; About = (Say 'Corta e junta vídeos' 'Cuts and joins videos') }
    @{ Name = 'Smooth Voice'; About = (Say 'Gravador de voz' 'Voice recorder') }
    @{ Name = 'Smooth Paint'; About = (Say 'Desenho e edição de imagem' 'Drawing and image editing'); Types = 'png jpg jpeg bmp' }
    @{ Name = 'Smooth Terminal'; About = (Say 'Terminal' 'Terminal') }
    @{ Name = 'Smooth Settings'; About = (Say 'Configurações do Windows' 'Windows settings') }
    @{ Name = 'Smooth PDF'; About = (Say 'Leitor de PDF' 'PDF reader'); Types = 'pdf' }
    @{ Name = 'Smooth Find'; About = (Say 'Busca de arquivos no computador todo' 'Finds files across the whole computer') }
    @{ Name = 'Smooth Disk'; About = (Say 'O que ocupa espaço no disco' 'What takes up disk space') }
    @{ Name = 'Smooth Emoji'; About = (Say 'Emojis e símbolos' 'Emoji and symbols') }
    @{ Name = 'Smooth Zones'; About = (Say 'Janelas arrumadas em zonas' 'Windows arranged in zones') }
    @{ Name = 'Smooth Send'; About = (Say 'Troca arquivos com o celular pelo Wi-Fi' 'Swaps files with your phone over Wi-Fi') }
    @{ Name = 'Smooth Pass'; About = (Say 'Cofre de senhas' 'Password vault') }
    @{ Name = 'Smooth Crew'; About = (Say 'Equipe de agentes' 'Team of agents') }
    @{ Name = 'Smooth Mail'; About = (Say 'E-mail' 'Mail') }
    @{ Name = 'Smooth Calendar'; About = (Say 'Calendário' 'Calendar'); Types = 'ics' }
    @{ Name = 'Smooth Desk'; About = (Say 'Área de trabalho' 'Desktop') }
    @{ Name = 'Smooth Camera'; About = (Say 'Câmera' 'Camera') }
    @{ Name = 'Smooth Weather'; About = (Say 'Clima' 'Weather') }
    @{ Name = 'Smooth Sticky'; About = (Say 'Notas adesivas' 'Sticky notes') }
    @{ Name = 'Smooth Todo'; About = (Say 'Lista de tarefas' 'To-do list') }
    @{ Name = 'Smooth Speak'; About = (Say 'Lê textos em voz alta' 'Reads texts aloud') }
    @{ Name = 'Smooth Color'; About = (Say 'Conta-gotas' 'Color picker') }
    @{ Name = 'Smooth Steps'; About = (Say 'Gravador de passos' 'Steps recorder'); Types = 'passos' }
    @{ Name = 'Smooth Monitor'; About = (Say 'Monitor do computador' 'Computer monitor') }
    @{ Name = 'Smooth Night'; About = (Say 'Luz noturna' 'Night light') }
    @{ Name = 'Smooth Guard'; About = (Say 'Segurança e vírus' 'Security and viruses') }
    @{ Name = 'Smooth Music'; About = (Say 'Tocador do YouTube Music' 'YouTube Music player') }
    @{ Name = 'Smooth Fonts'; About = (Say 'Fontes e mapa de caracteres' 'Fonts and character map'); Types = 'ttf otf ttc' }
    @{ Name = 'Smooth Backup'; About = (Say 'Cópias das pastas, com versões' 'Folder backups, with versions') }
    @{ Name = 'Smooth Scan'; About = (Say 'Digitaliza papéis e fotos' 'Scans papers and photos') }
    @{ Name = 'Smooth Drives'; About = (Say 'Cuida dos discos' 'Looks after the drives') }
    @{ Name = 'Smooth Store'; About = (Say 'Acha, instala e atualiza programas' 'Finds, installs and updates programs') }
    @{ Name = 'Smooth Board'; About = (Say 'Quadro branco sem fim' 'An endless whiteboard') }
    @{ Name = 'Smooth Games'; About = (Say 'Paciência, FreeCell, Spider e Campo minado' 'Solitaire, FreeCell, Spider and Minesweeper') }
    @{ Name = 'Smooth Write'; About = (Say 'Editor de documentos' 'Document editor'); Types = 'rtf docx' }
    @{ Name = 'Smooth People'; About = (Say 'Contatos' 'Contacts'); Types = 'vcf' }
    @{ Name = 'Smooth Compare'; About = (Say 'Compara arquivos e pastas' 'Compares files and folders') }
    @{ Name = 'Smooth Remap'; About = (Say 'Teclas, atalhos e textos rápidos' 'Keys, shortcuts and quick texts') }
    @{ Name = 'Smooth Mixer'; About = (Say 'Volume de cada programa' 'Volume of each program') }
    @{ Name = 'Smooth Saver'; About = (Say 'Proteção de tela' 'Screen saver') }
    @{ Name = 'Smooth Resize'; About = (Say 'Muda tamanho e formato de imagens' 'Changes the size and format of images') }
    @{ Name = 'Smooth Net'; About = (Say 'Testa a internet e mostra a rede' 'Tests the internet and shows the network') }
    @{ Name = 'Smooth Clean'; About = (Say 'Limpeza do disco' 'Disk cleanup') }
    @{ Name = 'Smooth Bin'; About = (Say 'Lixeira: ver, restaurar e apagar de vez' 'Recycle Bin: see, restore and delete for good') }
    @{ Name = 'Smooth Lens'; About = (Say 'Lupa' 'Magnifier') }
    @{ Name = 'Smooth Keys'; About = (Say 'Teclado na tela' 'On-screen keyboard') }
    @{ Name = 'Smooth Run'; About = (Say 'Executar programas, pastas e endereços' 'Runs programs, folders and addresses') }
    @{ Name = 'Smooth Manage'; About = (Say 'Gerenciador do computador' 'Computer management') }
    @{ Name = 'Smooth Registry'; About = (Say 'Editor do Registro' 'Registry editor'); Types = 'reg' }
    @{ Name = 'Smooth Info'; About = (Say 'Propriedades e Abrir com' 'Properties and Open with'); Quiet = $true }
    @{ Name = 'Smooth Rename'; About = (Say 'Renomear vários de uma vez' 'Renames many at once'); Quiet = $true }
    @{ Name = 'Smooth Look'; About = (Say 'Prévia com a barra de espaço' 'Preview with the space bar'); Quiet = $true }
    @{ Name = 'Smooth Update'; About = (Say 'Atualiza os programas Smooth' 'Updates the Smooth programs') }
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
        Set-Value "$shell\open" '' (Say 'Abrir no Smooth Files' 'Open in Smooth Files')
        Set-Value "$shell\open" 'Icon' "`"$exe`""
        Set-Value "$shell\open\command" '' "`"$exe`" `"%1`""
        Set-Value $shell '' 'open'
    }
    Set-Value "$newWindow\shell\OpenNewWindow\command" '' "`"$exe`""
    Set-Value "$newWindow\shell\OpenNewWindow\command" 'DelegateExecute' ''
}

# O que o Windows e a Microsoft põem no menu do botão direito e no Win+R, com os programas deles.
$antes = "$Chave\Smooth Apps\Antes"
$blocked = "$Chave\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked"
$theirs = @{
    '{CA6CC9F1-867A-481E-951E-A28C5E4F01EA}' = 'Bloco de Notas'
    '{2430F218-B743-4FD6-97BF-5C76541B4AE9}' = 'Paint'
    '{9F156763-7844-4DC4-B2B1-901F640F5155}' = 'Terminal'
}
$menus = @(
    @{ At = '*'; App = 'Smooth Notes'; Say = (Say 'Editar no Smooth Notes' 'Edit in Smooth Notes'); File = '%1' }
    @{ At = 'SystemFileAssociations\image'; App = 'Smooth Paint'; Say = (Say 'Editar no Smooth Paint' 'Edit in Smooth Paint'); File = '%1' }
    @{ At = 'SystemFileAssociations\video'; App = 'Smooth Clip'; Say = (Say 'Editar no Smooth Clip' 'Edit in Smooth Clip'); File = '%1' }
    @{ At = 'Directory'; App = 'Smooth Terminal'; Say = (Say 'Abrir no Smooth Terminal' 'Open in Smooth Terminal'); File = '%1' }
    @{ At = 'Directory\Background'; App = 'Smooth Terminal'; Say = (Say 'Abrir no Smooth Terminal' 'Open in Smooth Terminal'); File = '%V' }
)
# Tipos em que "Editar" ou "Abrir" ainda chama o Bloco de Notas antigo.
$texts = 'SystemFileAssociations\text', 'batfile', 'cmdfile', 'regfile', 'VBSFile', 'VBEFile', 'JSFile', 'JSEFile', 'WSFFile', 'inifile', 'inffile', 'txtfile', 'txtfilelegacy'
$runs = @{ 'notepad.exe' = 'Smooth Notes'; 'mspaint.exe' = 'Smooth Paint'; 'SnippingTool.exe' = 'Smooth Snip'; 'regedit.exe' = 'Smooth Registry'; 'osk.exe' = 'Smooth Keys'; 'magnify.exe' = 'Smooth Lens'; 'cleanmgr.exe' = 'Smooth Clean'; 'dfrgui.exe' = 'Smooth Drives'; 'sndvol.exe' = 'Smooth Mixer'; 'write.exe' = 'Smooth Write'; 'wordpad.exe' = 'Smooth Write' }
function Test-Ours([string]$command) { $command -like '*\Smooth Apps\Smooth *.exe*' -or $command -like "*$Destino\*" }
function Restore-Menus {
    foreach ($m in $menus) { $user.DeleteSubKeyTree("$classes\$($m.At)\shell\$($m.App -replace ' ', '.')", $false) }
    foreach ($id in ([string](Get-Value $antes 'Bloqueados')) -split ' ' | Where-Object { $_ }) { Remove-Value $blocked $id }
    Remove-Value $antes 'Bloqueados'
    foreach ($t in $texts) {
        foreach ($v in 'edit', 'open') {
            if (Test-Ours (Get-Value "$classes\$t\shell\$v\command" '')) {
                Remove-Value "$classes\$t\shell\$v\command" ''
                foreach ($k in "$t\shell\$v\command", "$t\shell\$v", "$t\shell", $t) { Remove-Empty "$classes\$k" }
            }
        }
    }
    foreach ($n in $runs.Keys) {
        $path = "$Chave\Microsoft\Windows\CurrentVersion\App Paths\$n"
        if (Test-Ours (Get-Value $path '')) {
            $before = [string](Get-Value $antes $n)
            # O programa da Microsoft muda de pasta a cada versão; um caminho que não existe mais não volta.
            if ($before -and (Test-Path $before)) { Set-Value $path '' $before } else { Remove-Value $path ''; Remove-Empty $path }
        }
        Remove-Value $antes $n
    }
}
function Set-Menus {
    foreach ($m in $menus) {
        $exe = Join-Path $Destino "$($m.App).exe"
        $k = "$classes\$($m.At)\shell\$($m.App -replace ' ', '.')"
        Set-Value $k 'MUIVerb' $m.Say
        Set-Value $k 'Icon' "`"$exe`""
        Set-Value "$k\command" '' "`"$exe`" `"$($m.File)`""
    }
    # O que a pessoa já tinha bloqueado não é nosso para desbloquear depois.
    $new = @($theirs.Keys | Where-Object { $null -eq (Get-Value $blocked $_) })
    foreach ($id in $new) { Set-Value $blocked $id "Smooth Apps: $($theirs[$id])" }
    if ($new) { Set-Value $antes 'Bloqueados' ($new -join ' ') }
    $notes = Join-Path $Destino 'Smooth Notes.exe'
    foreach ($t in $texts) {
        foreach ($v in 'edit', 'open') {
            $k = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey("Software\Classes\$t\shell\$v\command")
            if ($null -eq $k) { continue }
            $now = [string]$k.GetValue('')
            $k.Dispose()
            # Se a pessoa já tinha posto outro editor, ele fica.
            if ($now -match '\\notepad\.exe"?\s+"?%1"?\s*$' -and -not (Get-Value "$classes\$t\shell\$v\command" '')) { Set-Value "$classes\$t\shell\$v\command" '' "`"$notes`" `"%1`"" }
        }
    }
    foreach ($n in $runs.Keys) {
        $path = "$Chave\Microsoft\Windows\CurrentVersion\App Paths\$n"
        $before = [string](Get-Value $path '')
        if ($before -and $before -notlike '*\WindowsApps\Microsoft.*') { continue }
        if ($before) { Set-Value $antes $n $before }
        Set-Value $path '' (Join-Path $Destino "$($runs[$n]).exe")
    }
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
# Um arquivo em uso sai do caminho com outro nome, e é apagado na próxima vez.
function Clear-Old { Get-ChildItem $Destino -Filter 'Smooth *.velha' -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue }
function Clear-File([string]$name) {
    $old = Join-Path $Destino $name
    if (-not (Test-Path $old)) { return }
    Remove-Item $old -Force -ErrorAction SilentlyContinue
    if (Test-Path $old) { Move-Item $old (Join-Path $Destino "$([IO.Path]::GetFileNameWithoutExtension($name)) $(Get-Date -Format yyyyMMddHHmmss).velha") }
}
function Clear-Dialog { Clear-Old; Clear-File $dll }
# O Smooth Crew que o Claude Code ou o Codex abriu, sem janela, para falar com a equipe.
function Test-Bridge($p) {
    if ($p.Name -ne 'Smooth Crew') { return $false }
    [string](Get-CimInstance Win32_Process -Filter "ProcessId=$($p.Id)" -ErrorAction SilentlyContinue).CommandLine -match '\.exe"?\s+"?--mcp("|\s|$)'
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
# Esses não precisam fechar: seguem com o programa de antes até a conversa de lá acabar.
$bridges = @($open | Where-Object { Test-Bridge $_ })
if (-not $Remover) { $open = @($open | Where-Object { $bridges.Id -notcontains $_.Id }) }
if ($open -and $Atualizar) { throw "$(Say 'Ainda estão abertos' 'Still open'): $((($open | ForEach-Object Name) | Sort-Object -Unique) -join ', ')" }
if ($open) {
    Write-Host "$(Say 'Feche antes' 'Close first'): $((($open | ForEach-Object Name) | Sort-Object -Unique) -join ', ')"
    foreach ($n in 'Smooth Zones', 'Smooth Remap', 'Smooth Night') { if ($open | Where-Object Name -eq $n) { Write-Host (Say "O $n sai pelo botão direito no ícone dele, perto do relógio." "$n quits from the right-click menu of its icon, near the clock.") } }
    if ($open | Where-Object Name -eq 'Smooth Desk') { Write-Host (Say 'O Smooth Desk sai pelo botão direito num espaço vazio da área de trabalho, em "Voltar para a área do Windows".' 'Smooth Desk quits from the right-click menu on an empty spot of the desktop, "Back to the Windows desktop".') }
    if ($Remover -and $bridges) { Write-Host (Say 'O Smooth Crew está em uso por uma conversa do Claude Code ou do Codex: feche-a antes.' 'Smooth Crew is in use by a Claude Code or Codex conversation: close it first.') }
    exit 1
}

if ($Remover) {
    Restore-Folders
    Restore-Menus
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
    Write-Host (Say 'Pronto: os programas Smooth saíram e as pastas voltaram a abrir no Explorador.' 'Done: the Smooth programs are gone and folders open in Explorer again.')
    if (Get-ChildItem $Destino -Filter '*.velha' -ErrorAction SilentlyContinue) { Write-Host (Say "Sobrou em $Destino um arquivo que outro programa ainda usa; pode apagar a pasta depois de reiniciar." "A file in $Destino is still in use by another program; you can delete the folder after restarting.") }
    exit 0
}

$missing = @($apps | Where-Object { -not (Test-Path (Join-Path $PSScriptRoot "$($_.Name).exe")) } | ForEach-Object { $_.Name })
if ($missing -and $Atualizar) { throw "$(Say 'O pacote veio sem' 'The package is missing'): $($missing -join ', ')" }
if ($missing) {
    Write-Host "$(Say 'Faltam nesta pasta' 'Missing from this folder'): $($missing -join ', ')"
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
if ($bridges -and $PSScriptRoot -ne $Destino) { Clear-File 'Smooth Crew.exe' }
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
# Quem pediu para deixar os menus como eram não é perguntado de novo a cada versão.
if ($Atualizar -and (Get-Value "$Chave\Smooth Apps" 'SemMenus')) { $SemMenus = $true }
Restore-Menus
if ($SemMenus) { Set-Value "$Chave\Smooth Apps" 'SemMenus' 1 } else { Remove-Value "$Chave\Smooth Apps" 'SemMenus'; Set-Menus }

# A versão é a que está escrita nos programas.
$versao = (Get-Item (Join-Path $Destino 'Smooth Files.exe')).VersionInfo.ProductVersion
$gone = "$Chave\Microsoft\Windows\CurrentVersion\Uninstall\Smooth Apps"
Set-Value $gone 'DisplayName' 'Smooth Apps'
Set-Value $gone 'DisplayVersion' $versao
Set-Value $gone 'DisplayIcon' (Join-Path $Destino 'Smooth Files.exe')
Set-Value $gone 'InstallLocation' $Destino
Set-Value $gone 'UninstallString' "powershell.exe -ExecutionPolicy Bypass -File `"$(Join-Path $Destino 'instalar.ps1')`" -Remover"
Set-Value $gone 'NoModify' 1
Set-Value $gone 'NoRepair' 1
Update-Shell
Write-Host (Say "Pronto: $($apps.Count) programas em $Destino" "Done: $($apps.Count) programs in $Destino")
if (-not $SemPastas) { Write-Host (Say 'Pastas e Win+E agora abrem no Smooth Files.' 'Folders and Win+E now open in Smooth Files.') }
if (-not $SemMenus) { Write-Host (Say 'Os menus do botão direito agora chamam os programas Smooth. No Explorador, isso vale a partir do próximo login.' 'Right-click menus now call the Smooth programs. In Explorer, from the next sign-in.') }
if (Test-Dialog) { Write-Host (Say 'As janelas de abrir e salvar dos outros programas agora são o Smooth Files.' 'The open and save windows of other programs are now Smooth Files.') }
if ($Atualizar) {
    Remove-Item $bak -Recurse -Force -ErrorAction SilentlyContinue
    Open-Again '--pronto' $versao
}
