@echo off
rem Starts the server in Docker and shows its log. The first time, it downloads the server.
rem Closing this window leaves the server running. Stop.bat stops it.
title eve-rs server log
cd /d "%~dp0"

rem The server only looks for these when it starts
if not exist "config\certificates\gateway-dns-cert.pem" (
    echo Run Patch.bat first. It makes the certificates the server needs.
    pause
    exit /b 1
)

docker compose up --detach

if errorlevel 1 (
    echo.
    echo The server didn't start. Is Docker Desktop running?
    pause
    exit /b 1
)

echo.
echo The server is running. You can close this window, and stop the server with Stop.bat
echo.

docker compose logs --follow
