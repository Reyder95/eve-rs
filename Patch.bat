@echo off
rem Sets a clean client up for this server. Run without options, it asks which client.
rem Options go straight to the patcher: [client folder] --check, --undo, --yes
cd /d "%~dp0"

cargo run --quiet -p patcher -- %*

rem Stays open so the result can be read
pause
