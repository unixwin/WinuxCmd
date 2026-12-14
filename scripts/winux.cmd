@echo off
rem No SETLOCAL: the generated batch updates the calling CMD environment.
rem FOR /F launches an intermediate cmd.exe; winux.ps1 finds its parent.
rem Keep dispatch label-free: repository policy checks batch files out with LF.
if /i "%~1"=="--workspace" (
    if "!"=="" (
        for /f "delims=" %%F in ('""%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "%~dp0winux.ps1" -CmdAction activate -WorkspaceRoot "%~dp0.." -CmdDelayedExpansion %2 %3 %4 %5 %6 %7 %8 %9"') do if exist "%%F" (call "%%F" & exit /b 0)
    ) else (
        for /f "delims=" %%F in ('""%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "%~dp0winux.ps1" -CmdAction activate -WorkspaceRoot "%~dp0.." %2 %3 %4 %5 %6 %7 %8 %9"') do if exist "%%F" (call "%%F" & exit /b 0)
    )
    exit /b 1
)
if "%~1"=="" (
    call "%~f0" activate
    exit /b
)
if "!"=="" (
    for /f "delims=" %%F in ('""%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "%~dp0winux.ps1" -CmdAction "%~1" -CmdDelayedExpansion"') do if exist "%%F" (call "%%F" & exit /b 0)
) else (
    for /f "delims=" %%F in ('""%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "%~dp0winux.ps1" -CmdAction "%~1""') do if exist "%%F" (call "%%F" & exit /b 0)
)
exit /b 1
