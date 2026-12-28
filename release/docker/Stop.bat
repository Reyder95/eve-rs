@echo off
rem Stops the server. The accounts are kept.
cd /d "%~dp0"

docker compose down

rem Stays open when something went wrong, so the reason can be read
if errorlevel 1 pause
