@echo off
rem Successful no-op unless this CMD process owns an activation snapshot.
call "%~dp0winux.cmd" deactivate
exit /b %errorlevel%
