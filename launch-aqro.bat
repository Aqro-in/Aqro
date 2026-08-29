@echo off
title Aqro Desktop
cd /d "%~dp0"

if exist "%~dp0dist-desktop\win-unpacked\Aqro.exe" (
    start "" "%~dp0dist-desktop\win-unpacked\Aqro.exe"
    exit
)

if exist "%~dp0release\win-unpacked\Aqro.exe" (
    start "" "%~dp0release\win-unpacked\Aqro.exe"
    exit
)

start "" /b npx.cmd electron .
exit
