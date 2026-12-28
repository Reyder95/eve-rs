@echo off
rem Starts the client for this server. Run without options, it asks how many to start.
rem Options go straight to the start tool: --clients <number>, --wait
cd /d "%~dp0"

if not "%~1"=="" goto :start

set "clients=1"
set /p "clients=How many clients? [1] "
"%~dp0start.exe" --clients %clients%
goto :done

:start
"%~dp0start.exe" %*

:done

rem Stays open when something went wrong, so the reason can be read
if errorlevel 1 pause
