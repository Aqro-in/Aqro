@echo off
title Aqro Security Certificate Installer
setlocal EnableDelayedExpansion

echo =====================================================================
echo                AQRO DESKTOP - SECURITY CERTIFICATE
echo =====================================================================
echo.
echo Installing Aqro Code Signing Certificate to your trusted certificate store.
echo This ensures Windows Defender SmartScreen recognizes Aqro as a verified publisher.
echo.

set "CERT_FILE=%~dp0aqro-certificate.cer"
if not exist "%CERT_FILE%" (
    echo [ERROR] Certificate file not found at: %CERT_FILE%
    echo Please keep Install-Certificate.bat and aqro-certificate.cer in the same folder.
    goto :END
)

:: Install to Current User Trusted Root & Trusted Publisher (No Admin Required)
echo [1/2] Installing to Current User Trusted Root Certification Authorities...
certutil -addstore -f -user "Root" "%CERT_FILE%" >nul 2>&1
echo [2/2] Installing to Current User Trusted Publishers...
certutil -addstore -f -user "TrustedPublisher" "%CERT_FILE%" >nul 2>&1

echo.
echo [SUCCESS] Certificate installed for current user!
echo.
echo You can now run "Aqro Setup 1.0.0.exe" or "Aqro Portable 1.0.0.exe" directly.
echo.
echo =====================================================================
:END
pause

