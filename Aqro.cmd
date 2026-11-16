@echo off
title Aqro
cd /d "%~dp0"
if exist "%~dp0release\Aqro.exe" (
    start "" "%~dp0release\Aqro.exe"
    exit
)
if exist "%~dp0target\release\Aqro.exe" (
    start "" "%~dp0target\release\Aqro.exe"
    exit
)
cargo run --release
