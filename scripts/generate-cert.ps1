$ErrorActionPreference = "Stop"

$certsDir = Join-Path $PSScriptRoot "..\certs"
if (-not (Test-Path $certsDir)) {
    New-Item -ItemType Directory -Path $certsDir -Force | Out-Null
}

$pfxPath = Join-Path $certsDir "aqro-code-signing.pfx"
$cerPath = Join-Path $certsDir "aqro-certificate.cer"

Write-Host "Creating Code Signing Certificate for Aqro..." -ForegroundColor Cyan

# Create Self-Signed Code Signing Certificate
$cert = New-SelfSignedCertificate `
    -Type CodeSigningCert `
    -Subject "CN=Aqro Desktop, O=Aqro Technologies, OU=Engineering, C=US" `
    -KeyUsage DigitalSignature `
    -FriendlyName "Aqro Code Signing Certificate" `
    -CertStoreLocation "Cert:\CurrentUser\My" `
    -NotAfter (Get-Date).AddYears(5)

$password = ConvertTo-SecureString -String "aqro" -Force -AsPlainText

# Export PFX with private key
Export-PfxCertificate -Cert $cert -FilePath $pfxPath -Password $password | Out-Null

# Export Public Certificate (.cer)
Export-Certificate -Cert $cert -FilePath $cerPath | Out-Null

Write-Host "Certificate generated successfully!" -ForegroundColor Green
Write-Host "  PFX: $pfxPath"
Write-Host "  CER: $cerPath"
Write-Host "  Thumbprint: $($cert.Thumbprint)"
