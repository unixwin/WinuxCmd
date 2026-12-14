@echo off
setlocal enabledelayedexpansion

:: WinuxCmd - CMD Environment Initializer
set SCRIPT_VERSION=0.16.0
set SCRIPT_DIR=%~dp0
if "%SCRIPT_DIR:~-1%"=="\" set "SCRIPT_DIR=%SCRIPT_DIR:~0,-1%"
set "PS=%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe"
if not exist "%PS%" set "PS=powershell.exe"

:: Check for --install flag
if /i "%~1"=="--install" goto :install_permanent
if /i "%~1"=="--uninstall" goto :uninstall_permanent
if /i "%~1"=="--help" goto :show_help

:: Session activation shares the installed CMD lifecycle implementation.
:: No DOSKEY writes: existing user macros are never overwritten.
endlocal
if /i "%~1"=="--deactivate" (
    call "%~dp0winux.cmd" deactivate
    exit /b
)
if exist "%~dp0winuxcmd.exe" (
    call "%~dp0winux.cmd" activate
    exit /b
)
call "%~dp0activate-workspace.cmd" %*
exit /b %errorlevel%

:: ========== Install to AutoRun (Permanent) ==========
:install_permanent
echo.
echo [WinuxCmd] Installing to AutoRun...
echo.
echo NOTE: Due to CMD limitations, AutoRun cannot create DOSKEY macros.
echo       Only PATH will be set automatically.
echo.

:: Re-initialize variables (since we're after endlocal)
set SCRIPT_DIR=%~dp0
if "%SCRIPT_DIR:~-1%"=="\" set "SCRIPT_DIR=%SCRIPT_DIR:~0,-1%"

:: Find WinuxCmd again
set WINUXCMD_BIN=
if exist "%SCRIPT_DIR%\..\build-dev\usr\bin\winuxcmd.exe" (
    set WINUXCMD_BIN=%SCRIPT_DIR%\..\build-dev\usr\bin
) else if exist "%LOCALAPPDATA%\WinuxCmd\WinuxCmd-0.16.0-win-x64\usr\bin\winuxcmd.exe" (
    set WINUXCMD_BIN=%LOCALAPPDATA%\WinuxCmd\WinuxCmd-0.16.0-win-x64\usr\bin
) else if exist "%SCRIPT_DIR%\..\build-dev\winuxcmd.exe" (
    set WINUXCMD_BIN=%SCRIPT_DIR%\..\build-dev
) else if exist "%LOCALAPPDATA%\WinuxCmd\WinuxCmd-0.16.0-win-x64\winuxcmd.exe" (
    set WINUXCMD_BIN=%LOCALAPPDATA%\WinuxCmd\WinuxCmd-0.16.0-win-x64
)

if "%WINUXCMD_BIN%"=="" (
    echo [ERROR] WinuxCmd not found.
    exit /b 1
)

:: Normalize path
if "%WINUXCMD_BIN:~-1%"=="\" set "WINUXCMD_BIN=%WINUXCMD_BIN:~0,-1%"
for %%I in ("!WINUXCMD_BIN!") do set "WINUXCMD_BIN=%%~fI"

:: Registry access must not depend on PATH (a long PATH can hide system tools).
set "REG=%SystemRoot%\System32\reg.exe"
if not exist "%REG%" (
    echo [ERROR] reg.exe not found: %REG%
    exit /b 1
)

:: The key is overridable so tests never touch the real shell's AutoRun.
set "AUTORUN_KEY=!WINUXCMD_AUTORUN_KEY!"
if "!AUTORUN_KEY!"=="" set "AUTORUN_KEY=HKCU\Software\Microsoft\Command Processor"

:: The generated script lives in LOCALAPPDATA, not TEMP, so a temp cleanup
:: cannot silently disable a "permanent" activation. WINUXCMD_AUTORUN_SCRIPT
:: is a test hook; production always uses %LOCALAPPDATA%\WinuxCmd.
set "AUTORUN_SCRIPT=!WINUXCMD_AUTORUN_SCRIPT!"
if "!AUTORUN_SCRIPT!"=="" (
    if defined LOCALAPPDATA (
        set "AUTORUN_SCRIPT=!LOCALAPPDATA!\WinuxCmd\winuxcmd_autorun.cmd"
    ) else (
        set "AUTORUN_SCRIPT=!USERPROFILE!\AppData\Local\WinuxCmd\winuxcmd_autorun.cmd"
    )
)
for %%I in ("!AUTORUN_SCRIPT!") do set "AUTORUN_SCRIPT=%%~fI"
for %%I in ("!AUTORUN_SCRIPT!") do set "AUTORUN_DIR=%%~dpI"
if "!AUTORUN_DIR:~-1!"=="\" set "AUTORUN_DIR=!AUTORUN_DIR:~0,-1!"
if not exist "!AUTORUN_DIR!\" mkdir "!AUTORUN_DIR!" >nul 2>&1
if not exist "!AUTORUN_DIR!\" (
    echo [ERROR] Cannot create autorun directory: !AUTORUN_DIR!
    exit /b 1
)

call :query_autorun_value AutoRun
set "CURRENT=!QVALUE!"
set "HAS_CURRENT=!QEXISTS!"
call :query_autorun_value WinuxCmdOwnedAutoRun
set "OWNED=!QVALUE!"
set "HAS_OWNED=!QEXISTS!"
call :query_autorun_value WinuxCmdPreviousAutoRun
set "CHAIN=!QVALUE!"
set "HAS_CHAIN=!QEXISTS!"

:: The old version wrote %TEMP%\winuxcmd_autorun.cmd. Treat that exact value as
:: ours so an upgrade does not chain the stale TEMP script behind the new one.
set "LEGACY_SCRIPT=!USERPROFILE!\AppData\Local\Temp\winuxcmd_autorun.cmd"
set "OUR_VALUE=!AUTORUN_SCRIPT!"
set "ALREADY_OURS="
if /i "!CURRENT!"=="!OUR_VALUE!" set "ALREADY_OURS=1"
if defined HAS_OWNED if /i "!CURRENT!"=="!OWNED!" set "ALREADY_OURS=1"
if /i "!CURRENT!"=="!LEGACY_SCRIPT!" set "ALREADY_OURS=1"

:: Never chain our script to itself, and repair a previously broken self-chain.
if defined HAS_CHAIN if /i "!CHAIN!"=="!OUR_VALUE!" (
    "%REG%" delete "!AUTORUN_KEY!" /v WinuxCmdPreviousAutoRun /f >nul 2>&1
    set "CHAIN="
    set "HAS_CHAIN="
)
if defined HAS_CHAIN if /i "!CHAIN!"=="!OWNED!" (
    "%REG%" delete "!AUTORUN_KEY!" /v WinuxCmdPreviousAutoRun /f >nul 2>&1
    set "CHAIN="
    set "HAS_CHAIN="
)
set "CHAIN_TO="
if defined ALREADY_OURS if defined HAS_CHAIN set "CHAIN_TO=!CHAIN!"
if not defined ALREADY_OURS if defined HAS_CURRENT set "CHAIN_TO=!CURRENT!"

:: Write the generated script first; the registry value must point at a real file.
:: A previous AutoRun that is a single path containing spaces must be quoted so
:: the chained script keeps working; an already quoted value is used verbatim.
set "CHAIN_CMD="
if defined CHAIN_TO set "CHAIN_CMD=!CHAIN_TO!"
if defined CHAIN_CMD (
    set "CHAIN_NOQUOTE=!CHAIN_CMD:"=!"
    set "CHAIN_HAS_QUOTE="
    if not "!CHAIN_NOQUOTE!"=="!CHAIN_CMD!" set "CHAIN_HAS_QUOTE=1"
    set "CHAIN_IS_PATH="
    if "!CHAIN_CMD:~1,2!"==":\" set "CHAIN_IS_PATH=1"
    if "!CHAIN_CMD:~0,2!"=="\\" set "CHAIN_IS_PATH=1"
    if defined CHAIN_IS_PATH if not defined CHAIN_HAS_QUOTE if not "!CHAIN_CMD!"=="!CHAIN_CMD: =!" set "CHAIN_CMD="!CHAIN_CMD!""
)
> "!AUTORUN_SCRIPT!" (
    echo @echo off
    if defined CHAIN_CMD echo call !CHAIN_CMD!
    echo set "PATH=!WINUXCMD_BIN!;%%PATH%%"
)

:: Record provenance before claiming the key: OwnedAutoRun is the exact value we
:: will write, PreviousAutoRun is the foreign value we must put back.
"%REG%" add "!AUTORUN_KEY!" /v WinuxCmdOwnedAutoRun /t REG_SZ /d "!OUR_VALUE!" /f >nul 2>&1
if errorlevel 1 (
    echo [ERROR] Failed to record WinuxCmd AutoRun ownership.
    exit /b 1
)
if defined CHAIN_TO (
    set "REG_VALUE=!CHAIN_TO!"
    call :write_reg_string WinuxCmdPreviousAutoRun
    if errorlevel 1 (
        echo [ERROR] Failed to record the previous AutoRun value.
        exit /b 1
    )
) else if not defined ALREADY_OURS (
    "%REG%" delete "!AUTORUN_KEY!" /v WinuxCmdPreviousAutoRun /f >nul 2>&1
)

"%REG%" add "!AUTORUN_KEY!" /v AutoRun /t REG_SZ /d "!OUR_VALUE!" /f >nul 2>&1
if errorlevel 1 (
    echo [ERROR] Failed to install WinuxCmd AutoRun.
    exit /b 1
)

if defined ALREADY_OURS (
    echo [INFO] WinuxCmd AutoRun is already installed: !OUR_VALUE!
) else (
    echo [OK] WinuxCmd AutoRun installed: !OUR_VALUE!
)
if defined CHAIN_TO echo [INFO] Preserved previous AutoRun and chained it: !CHAIN_TO!
echo.
echo USAGE INSTRUCTIONS:
echo   1. Close and reopen CMD
echo   2. Commands will be available via PATH (e.g., ls, cat, grep)
echo   3. For DOSKEY macros (tab completion), run: %~nx0
echo.
echo RECOMMENDED: Use temporary activation instead:
echo   cd /d "%SCRIPT_DIR%"
echo   %~nx0
exit /b 0

:: ========== Uninstall from AutoRun ==========
:uninstall_permanent
echo.
echo [WinuxCmd] Removing WinuxCmd AutoRun...
set "REG=%SystemRoot%\System32\reg.exe"
if not exist "%REG%" (
    echo [ERROR] reg.exe not found: %REG%
    exit /b 1
)
set "AUTORUN_KEY=!WINUXCMD_AUTORUN_KEY!"
if "!AUTORUN_KEY!"=="" set "AUTORUN_KEY=HKCU\Software\Microsoft\Command Processor"
set "AUTORUN_SCRIPT=!WINUXCMD_AUTORUN_SCRIPT!"
if "!AUTORUN_SCRIPT!"=="" (
    if defined LOCALAPPDATA (
        set "AUTORUN_SCRIPT=!LOCALAPPDATA!\WinuxCmd\winuxcmd_autorun.cmd"
    ) else (
        set "AUTORUN_SCRIPT=!USERPROFILE!\AppData\Local\WinuxCmd\winuxcmd_autorun.cmd"
    )
)
for %%I in ("!AUTORUN_SCRIPT!") do set "AUTORUN_SCRIPT=%%~fI"
for %%I in ("!AUTORUN_SCRIPT!") do set "AUTORUN_DIR=%%~dpI"
if "!AUTORUN_DIR:~-1!"=="\" set "AUTORUN_DIR=!AUTORUN_DIR:~0,-1!"

call :query_autorun_value AutoRun
set "CURRENT=!QVALUE!"
set "HAS_CURRENT=!QEXISTS!"
call :query_autorun_value WinuxCmdOwnedAutoRun
set "OWNED=!QVALUE!"
set "HAS_OWNED=!QEXISTS!"
call :query_autorun_value WinuxCmdPreviousAutoRun
set "CHAIN=!QVALUE!"
set "HAS_CHAIN=!QEXISTS!"

if not defined HAS_OWNED (
    if defined HAS_CURRENT (
        echo [INFO] AutoRun is not owned by WinuxCmd; left unchanged: !CURRENT!
    ) else (
        echo [INFO] No WinuxCmd AutoRun entry found.
    )
    exit /b 0
)
if not defined HAS_CURRENT (
    echo [INFO] WinuxCmd AutoRun entry is already absent.
    goto :uninstall_cleanup
)
if /i not "!CURRENT!"=="!OWNED!" (
    echo [INFO] AutoRun was changed after install; left unchanged: !CURRENT!
    exit /b 0
)

:: Restore only a value we actually chained; never restore ourselves.
set "RESTORE_VALUE="
if defined HAS_CHAIN set "RESTORE_VALUE=!CHAIN!"
if /i "!RESTORE_VALUE!"=="!OWNED!" set "RESTORE_VALUE="
if /i "!RESTORE_VALUE!"=="!AUTORUN_SCRIPT!" set "RESTORE_VALUE="

if defined RESTORE_VALUE (
    set "REG_VALUE=!RESTORE_VALUE!"
    call :write_reg_string AutoRun
    if errorlevel 1 (
        echo [ERROR] Failed to restore the previous AutoRun value.
        exit /b 1
    )
    echo [OK] Restored previous AutoRun: !RESTORE_VALUE!
) else (
    "%REG%" delete "!AUTORUN_KEY!" /v AutoRun /f >nul 2>&1
    echo [OK] Removed WinuxCmd AutoRun entry.
)

:uninstall_cleanup
"%REG%" delete "!AUTORUN_KEY!" /v WinuxCmdOwnedAutoRun /f >nul 2>&1
"%REG%" delete "!AUTORUN_KEY!" /v WinuxCmdPreviousAutoRun /f >nul 2>&1
if defined OWNED if exist "!OWNED!" (
    del "!OWNED!" /f /q >nul 2>&1
    echo [OK] Deleted WinuxCmd autorun script.
)
set "DIR_FILES="
if exist "!AUTORUN_DIR!\" for /f "delims=" %%F in ('dir /b "!AUTORUN_DIR!" 2^>nul') do set "DIR_FILES=1"
if not defined DIR_FILES if /i "!AUTORUN_DIR:~-9!"=="\WinuxCmd" rmdir "!AUTORUN_DIR!" >nul 2>&1
echo.
exit /b 0

:: Write an exact REG_SZ value. reg.exe cannot carry embedded double quotes and
:: & through a batch command line, so the value travels through a UTF-8 file and
:: PowerShell's registry API. %1 = value name; !REG_VALUE! = exact data.
:write_reg_string
set "REG_TMP=%TEMP%\winuxcmd_reg_!RANDOM!!RANDOM!.tmp"
> "!REG_TMP!" echo(!REG_VALUE!
set "WINUXCMD_REG_KEY=!AUTORUN_KEY!"
set "WINUXCMD_REG_NAME=%~1"
set "WINUXCMD_REG_FILE=!REG_TMP!"
"%PS%" -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; $k=$env:WINUXCMD_REG_KEY; $h=[Microsoft.Win32.Registry]::CurrentUser; if ($k -match '^HKLM\\') { $h=[Microsoft.Win32.Registry]::LocalMachine; $k=$k.Substring(5) } elseif ($k -match '^HKCU\\') { $k=$k.Substring(5) } elseif ($k -match '^HKEY_LOCAL_MACHINE\\') { $h=[Microsoft.Win32.Registry]::LocalMachine; $k=$k.Substring(19) } elseif ($k -match '^HKEY_CURRENT_USER\\') { $k=$k.Substring(18) }; $v=[IO.File]::ReadAllLines($env:WINUXCMD_REG_FILE)[0]; $s=$h.CreateSubKey($k); $s.SetValue($env:WINUXCMD_REG_NAME,$v,[Microsoft.Win32.RegistryValueKind]::String); $s.Close()"
set "SET_EXIT=!errorlevel!"
del "!REG_TMP!" >nul 2>&1
set "WINUXCMD_REG_KEY="
set "WINUXCMD_REG_NAME="
set "WINUXCMD_REG_FILE="
set "REG_VALUE="
exit /b !SET_EXIT!

:: Read one registry value without depending on PATH. Sets QVALUE and QEXISTS.
:query_autorun_value
set "QVALUE="
set "QEXISTS="
"%REG%" query "!AUTORUN_KEY!" /v "%~1" >nul 2>&1
if errorlevel 1 exit /b 0
set "QEXISTS=1"
for /f "tokens=2,*" %%A in ('""%REG%" query "!AUTORUN_KEY!" /v "%~1"" 2^>nul') do (
    if /i "%%A"=="REG_SZ" set "QVALUE=%%B"
)
exit /b 0

:: ========== Show Help ==========
:show_help
echo.
echo WinuxCmd CMD Initializer v%SCRIPT_VERSION%
echo ========================================
echo.
echo DESCRIPTION:
echo   Activates WinuxCmd in current CMD session or installs/uninstalls
echo   permanent AutoRun (PATH only).
echo.
echo USAGE:
echo   %~nx0              - Activate in current session
echo   %~nx0 --deactivate - Restore this session's saved environment
echo   %~nx0 --install    - Install to AutoRun (permanent)
echo   %~nx0 --uninstall  - Remove from AutoRun
echo   %~nx0 --help       - Show this help
echo.
echo NOTES:
echo   - AutoRun only sets PATH.
echo   - --deactivate restores this CMD session only; use --uninstall to remove AutoRun.
echo   - An existing AutoRun is preserved and chained, then restored on uninstall.
echo   - Generated script: %%LOCALAPPDATA%%\WinuxCmd\winuxcmd_autorun.cmd
echo   - Session activation preserves your existing DOSKEY macros.
echo   - Use temporary activation for full functionality.
echo.
exit /b 0
