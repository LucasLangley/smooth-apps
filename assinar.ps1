# Assina os programas de "dist" com um certificado seu, que já esteja no Windows.
#
#   powershell -ExecutionPolicy Bypass -File assinar.ps1                          lista os certificados que servem
#   powershell -ExecutionPolicy Bypass -File assinar.ps1 -Certificado <digital>   assina tudo
#
# "empacotar.ps1 -Assinar <digital>" compila e já chama este. Veja docs\assinatura.md.
param(
    $Certificado,
    [string]$Pasta = (Join-Path $PSScriptRoot 'dist'),
    # O carimbo de hora faz a assinatura valer depois que o certificado vence. Só o resumo do arquivo vai para lá.
    [string]$Carimbo = 'http://time.certum.pl'
)
$ErrorActionPreference = 'Stop'
if (-not $Certificado) {
    $all = @(Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Where-Object { $_.HasPrivateKey -and $_.NotAfter -gt (Get-Date) })
    if (-not $all) { Write-Host 'Nenhum certificado de assinatura de código neste Windows.' }
    foreach ($c in $all) { Write-Host "$($c.Thumbprint)  até $($c.NotAfter.ToString('yyyy-MM-dd'))  $($c.Subject)" }
    exit 0
}
$cert = if ($Certificado -is [Security.Cryptography.X509Certificates.X509Certificate2]) { $Certificado } else { Get-Item "Cert:\CurrentUser\My\$($Certificado -replace '\s')" }
# Só o que está solto na pasta: "anterior" guarda programas velhos.
$files = @(Get-ChildItem $Pasta -File | Where-Object { $_.Extension -in '.exe', '.dll', '.ps1' })
if (-not $files) { throw "Nada para assinar em $Pasta" }
$bad = @()
foreach ($f in $files) {
    $extra = if ($Carimbo) { @{ TimestampServer = $Carimbo } } else { @{} }
    $s = Set-AuthenticodeSignature -FilePath $f.FullName -Certificate $cert -HashAlgorithm SHA256 -IncludeChain NotRoot @extra
    if ($s.Status -ne 'Valid') { $bad += "$($f.Name): $($s.StatusMessage)" }
    elseif ($Carimbo -and -not $s.TimeStamperCertificate) { $bad += "$($f.Name): ficou sem o carimbo de hora" }
}
if ($bad) { throw "Não ficou bem assinado:`n$($bad -join "`n")" }
Write-Host "Assinados: $($files.Count) arquivos, por $($cert.Subject)"
