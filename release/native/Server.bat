@echo off
rem Runs the server. Close this window to stop it.
rem Options go straight to the server, like --port <number>
title eve-rs server
cd /d "%~dp0"

"%~dp0server.exe" %*

rem Stays open when something went wrong, so the reason can be read
if errorlevel 1 pause
