@echo off
rem CALL this entry point from another batch file. No persisted changes.
call "%~dp0winux.cmd" --workspace %*
exit /b %errorlevel%
