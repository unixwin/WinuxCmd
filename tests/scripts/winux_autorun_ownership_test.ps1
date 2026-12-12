param(
    [Parameter(Mandatory = $true)][string]$WinuxCmdPath,
    [string]$EvidenceDir
)
$ErrorActionPreference = "Stop"
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$WinuxCmdPath = (Resolve-Path -LiteralPath $WinuxCmdPath).Path
$tempRoot = Join-Path ([IO.Path]::GetTempPath()) ("winux-autorun-" + [guid]::NewGuid().ToString("N"))
$scripts = Join-Path $tempRoot "scripts"
$devDir = Join-Path $tempRoot "build-dev"
$scriptPath = Join-Path $tempRoot "WinuxCmd\winuxcmd_autorun.cmd"
$testKey = "HKCU\Software\WinuxCmd\Test222"
$parentKey = "HKCU\Software\WinuxCmd"
$testSubKey = "Software\WinuxCmd\Test222"
$parentSubKey = "Software\WinuxCmd"
$hive = [Microsoft.Win32.Registry]::CurrentUser
$passed = 0
$oldKey = $env:WINUXCMD_AUTORUN_KEY
$oldScript = $env:WINUXCMD_AUTORUN_SCRIPT
$parentExisted = $false
if ($EvidenceDir) { $null = New-Item -ItemType Directory -Path $EvidenceDir -Force }

function Get-Value([string]$Name) {
    $key = $script:hive.OpenSubKey($script:testSubKey, $false)
    if ($null -eq $key) { return $null }
    try {
        $names = @($key.GetValueNames())
        if ($names -notcontains $Name) { return $null }
        $value = $key.GetValue($Name, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        if ($null -eq $value) { return $null }
        return [string]$value
    } finally {
        $key.Close()
    }
}

function Set-Value([string]$Name, [string]$Value) {
    $key = $script:hive.CreateSubKey($script:testSubKey)
    try {
        $key.SetValue($Name, $Value, [Microsoft.Win32.RegistryValueKind]::String)
    } finally {
        $key.Close()
    }
}

function Clear-State {
    try {
        $script:hive.DeleteSubKeyTree($script:testSubKey, $false)
    } catch {
        # The key did not exist.
    }
    if (Test-Path -LiteralPath $scriptPath) { Remove-Item -LiteralPath $scriptPath -Force }
    $scriptDir = Split-Path -Parent $scriptPath
    if (Test-Path -LiteralPath $scriptDir) { Remove-Item -LiteralPath $scriptDir -Recurse -Force }
}

function Invoke-Init {
    param([string]$Argument)
    $wrapper = Join-Path $tempRoot ("invoke-" + $Argument.TrimStart("-") + ".cmd")
    $content = "@echo off`r`ncall `"$scripts\winuxcmd_init.cmd`" $Argument`r`nexit /b %errorlevel%`r`n"
    [IO.File]::WriteAllText($wrapper, $content, [Text.Encoding]::ASCII)
    $previous = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        $output = & $env:ComSpec /d /c ('"' + $wrapper + '"') 2>&1
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $previous
    }
    $text = (($output | ForEach-Object { "$_" }) -join "`n")
    return [pscustomobject]@{ Code = $code; Output = $text }
}

function Get-ScriptText {
    if (-not (Test-Path -LiteralPath $scriptPath)) { return $null }
    return (Get-Content -LiteralPath $scriptPath -Raw)
}

function Check([bool]$Condition, [string]$Label) {
    if (-not $Condition) { throw "FAILED: $Label" }
    $script:passed++
}

function Check-Equal([string]$Actual, [string]$Expected, [string]$Label) {
    if ($Actual -cne $Expected) {
        throw "FAILED: $Label`n  expected: [$Expected]`n  actual:   [$Actual]"
    }
    $script:passed++
}

try {
    $null = New-Item -ItemType Directory -Path $scripts -Force
    $null = New-Item -ItemType Directory -Path $devDir -Force
    Copy-Item -LiteralPath (Join-Path $repoRoot "scripts\winuxcmd_init.cmd") -Destination $scripts
    Copy-Item -LiteralPath $WinuxCmdPath -Destination (Join-Path $devDir "winuxcmd.exe")

    $parentProbe = $hive.OpenSubKey($parentSubKey, $false)
    if ($null -ne $parentProbe) { $parentExisted = $true; $parentProbe.Close() }
    $env:WINUXCMD_AUTORUN_KEY = $testKey
    $env:WINUXCMD_AUTORUN_SCRIPT = $scriptPath

    Write-Host "CASE 1: uninstall before install is a no-op"
    Clear-State
    $run = Invoke-Init "--uninstall"
    Check ($run.Code -eq 0) "case1 exit 0"
    Check ($run.Output -match 'No WinuxCmd AutoRun entry found') "case1 message"
    Check ($null -eq (Get-Value "AutoRun")) "case1 no AutoRun value"
    Check (-not (Test-Path -LiteralPath $scriptPath)) "case1 no generated script"
    Write-Host "PASS case 1: 4 checks"

    Write-Host "CASE 2: foreign AutoRun is chained, double install keeps one chain, uninstall restores it"
    Clear-State
    $foreign = '"C:\Program Files (x86)\Clink & Co\clink.bat" --profile %USERPROFILE%\.clink'
    Set-Value "AutoRun" $foreign
    $run = Invoke-Init "--install"
    Check ($run.Code -eq 0) "case2 install exit 0"
    Check ($run.Output -match 'Preserved previous AutoRun') "case2 reports chaining"
    Check-Equal (Get-Value "AutoRun") $scriptPath "case2 AutoRun points at generated script"
    Check-Equal (Get-Value "WinuxCmdOwnedAutoRun") $scriptPath "case2 ownership marker"
    Check-Equal (Get-Value "WinuxCmdPreviousAutoRun") $foreign "case2 previous marker"
    $body = Get-ScriptText
    Check ($null -ne $body) "case2 generated script exists"
    Check ($body.IndexOf('call "C:\Program Files (x86)\Clink & Co\clink.bat" --profile %USERPROFILE%\.clink') -ge 0) "case2 chained call line"
    Check ($body.IndexOf('set "PATH=') -ge 0 -and $body.IndexOf('%PATH%') -ge 0) "case2 PATH line"
    $run = Invoke-Init "--install"
    Check ($run.Code -eq 0) "case2 second install exit 0"
    Check-Equal (Get-Value "WinuxCmdPreviousAutoRun") $foreign "case2 second install did not chain to itself"
    $body = Get-ScriptText
    $calls = ([regex]::Matches($body, 'call ')).Count
    Check ($calls -eq 1) "case2 second install kept exactly one call line"
    Check ($body.IndexOf($scriptPath) -lt 0) "case2 script never calls itself"
    $run = Invoke-Init "--uninstall"
    Check ($run.Code -eq 0) "case2 uninstall exit 0"
    Check ($run.Output -match 'Restored previous AutoRun') "case2 reports restore"
    Check-Equal (Get-Value "AutoRun") $foreign "case2 foreign value restored byte-identically"
    Check ($null -eq (Get-Value "WinuxCmdOwnedAutoRun")) "case2 owned marker removed"
    Check ($null -eq (Get-Value "WinuxCmdPreviousAutoRun")) "case2 previous marker removed"
    Check (-not (Test-Path -LiteralPath $scriptPath)) "case2 generated script deleted"
    Write-Host "PASS case 2: 18 checks"

    Write-Host "CASE 3: chained previous script runs before WinuxCmd PATH is set"
    Clear-State
    $probe = Join-Path $tempRoot "foreign probe.cmd"
    $marker = Join-Path $tempRoot "foreign-ran.txt"
    [IO.File]::WriteAllText($probe, "@echo off`r`necho foreign> `"$marker`"`r`n", [Text.Encoding]::ASCII)
    Set-Value "AutoRun" $probe
    $null = Invoke-Init "--install"
    $body = Get-ScriptText
    Check ($body.IndexOf('call "' + $probe + '"') -ge 0) "case3 spaced previous path is quoted"
    $run = Invoke-Init "--uninstall"
    Check ($run.Code -eq 0) "case3 uninstall exit 0"
    Check-Equal (Get-Value "AutoRun") $probe "case3 previous value restored"
    # Run the generated script once while it is installed, with a normal PATH.
    Clear-State
    Set-Value "AutoRun" $probe
    $null = Invoke-Init "--install"
    $savedPath = $env:PATH
    $previous = $ErrorActionPreference
    try {
        $env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"
        $generated = Join-Path $tempRoot "run-generated.cmd"
        [IO.File]::WriteAllText($generated, "@echo off`r`ncall `"$scriptPath`"`r`nexit /b %errorlevel%`r`n", [Text.Encoding]::ASCII)
        $ErrorActionPreference = "Continue"
        $run = & $env:ComSpec /d /c ('"' + $generated + '"') 2>&1
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $previous
        $env:PATH = $savedPath
    }
    Check ($code -eq 0) "case3 generated script exits 0"
    Check (Test-Path -LiteralPath $marker) "case3 chained previous script ran"
    $null = Invoke-Init "--uninstall"
    Write-Host "PASS case 3: 5 checks"

    Write-Host "CASE 4: clean install, uninstall, uninstall again"
    Clear-State
    $run = Invoke-Init "--install"
    Check ($run.Code -eq 0) "case4 install exit 0"
    Check-Equal (Get-Value "AutoRun") $scriptPath "case4 AutoRun installed"
    Check ($null -eq (Get-Value "WinuxCmdPreviousAutoRun")) "case4 no previous marker"
    $body = Get-ScriptText
    Check ($body.IndexOf('call ') -lt 0) "case4 clean script has no call line"
    $run = Invoke-Init "--uninstall"
    Check ($run.Code -eq 0) "case4 uninstall exit 0"
    Check ($null -eq (Get-Value "AutoRun")) "case4 AutoRun removed"
    Check ($null -eq (Get-Value "WinuxCmdOwnedAutoRun")) "case4 owned marker removed"
    Check (-not (Test-Path -LiteralPath $scriptPath)) "case4 generated script deleted"
    $run = Invoke-Init "--uninstall"
    Check ($run.Code -eq 0) "case4 second uninstall exit 0"
    Check ($run.Output -match 'No WinuxCmd AutoRun entry found') "case4 second uninstall message"
    Write-Host "PASS case 4: 10 checks"

    Write-Host "CASE 5: uninstall leaves a foreign value alone"
    Clear-State
    $foreign5 = "C:\other\loader.cmd"
    Set-Value "AutoRun" $foreign5
    $run = Invoke-Init "--uninstall"
    Check ($run.Code -eq 0) "case5 exit 0"
    Check ($run.Output -match 'not owned by WinuxCmd') "case5 message"
    Check-Equal (Get-Value "AutoRun") $foreign5 "case5 foreign value untouched"
    Write-Host "PASS case 5: 3 checks"

    Write-Host "CASE 6: a value changed after install is left alone"
    Clear-State
    $null = Invoke-Init "--install"
    $changed = "C:\mine\replacement.cmd"
    Set-Value "AutoRun" $changed
    $run = Invoke-Init "--uninstall"
    Check ($run.Code -eq 0) "case6 exit 0"
    Check ($run.Output -match 'changed after install') "case6 message"
    Check-Equal (Get-Value "AutoRun") $changed "case6 replacement untouched"
    Write-Host "PASS case 6: 3 checks"

    Write-Host "CASE 7: the legacy TEMP value is treated as ours, not chained"
    Clear-State
    $legacy = Join-Path $env:USERPROFILE "AppData\Local\Temp\winuxcmd_autorun.cmd"
    Set-Value "AutoRun" $legacy
    $run = Invoke-Init "--install"
    Check ($run.Code -eq 0) "case7 install exit 0"
    Check-Equal (Get-Value "AutoRun") $scriptPath "case7 new script owns AutoRun"
    Check ($null -eq (Get-Value "WinuxCmdPreviousAutoRun")) "case7 legacy value is not chained"
    $body = Get-ScriptText
    Check ($body.IndexOf('call ') -lt 0) "case7 script has no call line"
    $run = Invoke-Init "--uninstall"
    Check ($run.Code -eq 0) "case7 uninstall exit 0"
    Check ($null -eq (Get-Value "AutoRun")) "case7 AutoRun removed"
    Write-Host "PASS case 7: 6 checks"

    Write-Host "CASE 8: a command-line AutoRun is chained without being wrapped in quotes"
    Clear-State
    $commandLine = "doskey /macrofile=C:\macros.txt"
    Set-Value "AutoRun" $commandLine
    $run = Invoke-Init "--install"
    Check ($run.Code -eq 0) "case8 install exit 0"
    $body = Get-ScriptText
    Check ($body.IndexOf("call doskey /macrofile=C:\macros.txt") -ge 0) "case8 command line chained verbatim"
    $run = Invoke-Init "--uninstall"
    Check ($run.Code -eq 0) "case8 uninstall exit 0"
    Check-Equal (Get-Value "AutoRun") $commandLine "case8 command line restored"
    Write-Host "PASS case 8: 4 checks"

    Write-Host "CASE 9: the default generated script lives under LOCALAPPDATA, not TEMP"
    Clear-State
    $oldLocalAppData = $env:LOCALAPPDATA
    $fakeLocalAppData = Join-Path $tempRoot "localappdata"
    $null = New-Item -ItemType Directory -Path $fakeLocalAppData -Force
    $defaultScript = Join-Path $fakeLocalAppData "WinuxCmd\winuxcmd_autorun.cmd"
    try {
        $env:LOCALAPPDATA = $fakeLocalAppData
        $env:WINUXCMD_AUTORUN_SCRIPT = ""
        $run = Invoke-Init "--install"
        Check ($run.Code -eq 0) "case9 install exit 0"
        Check (Test-Path -LiteralPath $defaultScript) "case9 script created under LOCALAPPDATA"
        Check-Equal (Get-Value "AutoRun") $defaultScript "case9 AutoRun points at LOCALAPPDATA script"
        $run = Invoke-Init "--uninstall"
        Check ($run.Code -eq 0) "case9 uninstall exit 0"
        Check (-not (Test-Path -LiteralPath $defaultScript)) "case9 default script deleted"
    } finally {
        $env:LOCALAPPDATA = $oldLocalAppData
        $env:WINUXCMD_AUTORUN_SCRIPT = $scriptPath
    }
    Write-Host "PASS case 9: 5 checks"

    Write-Host "PASS: $passed autorun ownership checks"
} finally {
    try { $hive.DeleteSubKeyTree($testSubKey, $false) } catch { }
    if (-not $parentExisted) {
        try { $hive.DeleteSubKeyTree($parentSubKey, $false) } catch { }
    }
    if (Test-Path -LiteralPath $scriptPath) { Remove-Item -LiteralPath $scriptPath -Force -ErrorAction SilentlyContinue }
    $scriptDir = Split-Path -Parent $scriptPath
    if (Test-Path -LiteralPath $scriptDir) { Remove-Item -LiteralPath $scriptDir -Recurse -Force -ErrorAction SilentlyContinue }
    if ($EvidenceDir) { Copy-Item -Path (Join-Path $tempRoot "*") -Destination $EvidenceDir -Force -ErrorAction SilentlyContinue }
    Remove-Item -LiteralPath $tempRoot -Recurse -Force -ErrorAction SilentlyContinue
    $env:WINUXCMD_AUTORUN_KEY = $oldKey
    $env:WINUXCMD_AUTORUN_SCRIPT = $oldScript
}
