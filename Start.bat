@echo off
rem Starts the client for this server. Run without options, it asks how many to start.
rem Options go straight to the start tool: --clients <number>, --wait
cd /d "%~dp0"

if not "%~1"=="" goto :start

set "clients=1"
set /p "clients=How many clients? [1] "
cargo run --quiet -p start -- --clients %clients%
goto :done

:start
cargo run --quiet -p start -- %*

:done

rem Stays open when something went wrong, so the reason can be read
if errorlevel 1 pause
