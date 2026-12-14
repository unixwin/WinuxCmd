param(
    [Parameter(Mandatory = $true)][string]$WinuxCmdPath,
    [string]$EvidenceDir
)
$ErrorActionPreference = "Stop"
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$WinuxCmdPath = (Resolve-Path -LiteralPath $WinuxCmdPath).Path
$tempRoot = Join-Path ([IO.Path]::GetTempPath()) ("winux-lifecycle-" + [guid]::NewGuid().ToString("N"))
$null = New-Item -ItemType Directory -Path $tempRoot -Force
if ($EvidenceDir) { $null = New-Item -ItemType Directory -Path $EvidenceDir -Force }
$passed = 0
try {
    $scripts = Join-Path $tempRoot "scripts"
    $null = New-Item -ItemType Directory -Path $scripts
    foreach ($name in @("winux.ps1", "winux.cmd", "activate-workspace.ps1", "activate-workspace.cmd", "deactivate-workspace.ps1", "deactivate-workspace.cmd", "setup-workspace-bin.ps1", "winuxcmd_init.cmd")) {
        Copy-Item -LiteralPath (Join-Path $repoRoot "scripts\$name") -Destination $scripts
    }
    $null = New-Item -ItemType Directory -Path (Join-Path $tempRoot "src\commands") -Force
    foreach ($name in @("echo", "ls", "cat", "cp", "man")) {
        Set-Content -LiteralPath (Join-Path $tempRoot "src\commands\$name.cpp") -Value "// fixture name only"
        # Real WinuxCmd, not a renamed cmd.exe substitute.
        Copy-Item -LiteralPath $WinuxCmdPath -Destination (Join-Path $scripts "$name.exe")
    }
    Copy-Item -LiteralPath $WinuxCmdPath -Destination (Join-Path $scripts "winuxcmd.exe")
    $WinuxCmdPath = Join-Path $scripts "winuxcmd.exe"
    $psChild = Join-Path $tempRoot "lifecycle.ps1"
    @'
param([string]$Scripts, [string]$Binary, [string]$Mode, [string]$OutputDir, [string]$Engine)
$ErrorActionPreference = 'Stop'
function Snapshot {
    $envDump = @{}
    foreach ($entry in Get-ChildItem Env:) { $envDump[$entry.Name] = $entry.Value }
    $aliases = @(Get-Alias | Sort-Object Name | ForEach-Object { "$($_.Name)|$($_.Definition)|$($_.Options)|$($_.Description)" })
    $orderedEnv = [ordered]@{}
    foreach ($name in $envDump.Keys | Sort-Object) { $orderedEnv[$name] = $envDump[$name] }
    return (@{ Env = $orderedEnv; Aliases = $aliases; Input = [Console]::InputEncoding.CodePage; Console = [Console]::OutputEncoding.CodePage; Output = $global:OutputEncoding.CodePage; Modules = $env:PSModulePath; Events = @(Get-EventSubscriber).Count } | ConvertTo-Json -Depth 8 -Compress)
}
function CheckEqual([string]$Before, [string]$Label) {
    $after = Snapshot
    [IO.File]::WriteAllText((Join-Path $OutputDir "$Mode-$Label-after.json"), $after)
    if ($after -cne $Before) { throw "$Mode $Label snapshot differs" }
}
$env:WINUXCMD_HOME = 'prior home; ! % ^ &'
$env:WINUX_SHELL_GLOB = 'prior glob'
$env:PATH += ';;C:\literal%PATH%!bang^caret&and (paren)\中文;'
Set-Alias ls Get-Date -Scope Global -Option (Get-Alias ls).Options -Description 'user alias'
Remove-Item Alias:man -Force -ErrorAction SilentlyContinue
$before = Snapshot
[IO.File]::WriteAllText((Join-Path $OutputDir "$Mode-before.json"), $before)
& "$Scripts\deactivate-workspace.ps1"
CheckEqual $before 'without-activate'
if ($Mode -eq 'workspace') {
    & "$Scripts\activate-workspace.ps1" -WinuxCmdPath $Binary -Quiet
} else {
    & "$Scripts\winux.ps1" -Action activate
}
$active = Snapshot
if ($Mode -eq 'workspace') {
    & "$Scripts\activate-workspace.ps1" -WinuxCmdPath $Binary -Quiet
} else {
    & "$Scripts\winux.ps1" -Action activate
}
CheckEqual $active 'twice'
$result = & winuxcmd.exe echo activation-probe
if ($LASTEXITCODE -ne 0 -or "$result" -cne 'activation-probe') { throw 'real WinuxCmd command failed' }
Write-Host "COMMAND: $result"
# Status/list must not discard or restore active state.
& "$Scripts\winux.ps1" -Action status
CheckEqual $active 'status'
# A child inherits the active environment but must not own our state.
$child = @"
`$p = `$env:PATH
& '$Scripts\deactivate-workspace.ps1'
if (`$env:PATH -cne `$p) { exit 41 }
"@
& (Get-Process -Id $PID).Path -NoProfile -Command $child
if ($LASTEXITCODE -ne 0) { throw 'unactivated child was affected' }
# Snapshot rollback is intentional, not prefix stripping of a subsequently edited PATH.
$env:PATH += ';C:\user-edit-after-activation'
& "$Scripts\deactivate-workspace.ps1"
CheckEqual $before 'roundtrip'
& "$Scripts\deactivate-workspace.ps1"
CheckEqual $before 'twice-deactivate'
Write-Host "PASS PowerShell ($Engine) ${Mode}: 7 checks; full environment/aliases/encodings/events byte-identical"
'@ | Set-Content -LiteralPath $psChild -Encoding UTF8
    foreach ($engine in @("pwsh", "powershell")) {
        foreach ($mode in @("workspace", "installed")) {
            $output = & $engine -NoProfile -ExecutionPolicy Bypass -File $psChild -Scripts $scripts -Binary $WinuxCmdPath -Mode $mode -OutputDir $tempRoot -Engine $engine 2>&1
            $output | ForEach-Object { Write-Host $_ }
            if ($LASTEXITCODE -ne 0) { throw "$engine $mode failed: $LASTEXITCODE" }
            $passed += 7
        }
    }
    $dumpScript = Join-Path $tempRoot "dump.ps1"
    @'
param([string]$Path)
$values = [ordered]@{}
foreach ($entry in Get-ChildItem Env: | Sort-Object Name) { $values[$entry.Name] = $entry.Value }
[IO.File]::WriteAllText($Path, ($values | ConvertTo-Json -Compress))
'@ | Set-Content -LiteralPath $dumpScript -Encoding UTF8
    $dump = "`"$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe`" -NoProfile -File `"$dumpScript`""
    $isolated = Join-Path $tempRoot "isolated.cmd"
    [IO.File]::WriteAllText($isolated, (@"
@echo off
$dump "%~1-before.json"
call "$scripts\deactivate-workspace.cmd"
if errorlevel 1 exit /b 1
$dump "%~1-after.json"
exit /b 0
"@ -replace "`r?`n", "`r`n"), [Text.Encoding]::ASCII)
    foreach ($delayed in @("off", "on")) {
        foreach ($mode in @("workspace", "installed", "legacy")) {
            $prefix = Join-Path $tempRoot "cmd-$mode-$delayed"
            $activate = switch ($mode) {
                "workspace" { "call `"$scripts\activate-workspace.cmd`" -WinuxCmdPath `"$WinuxCmdPath`"" }
                "installed" { "call `"$scripts\winux.cmd`" activate" }
                "legacy" { "call `"$scripts\winuxcmd_init.cmd`"" }
            }
            $batch = @"
@echo off
$dump "$prefix-before.json"
call "$scripts\deactivate-workspace.cmd"
if errorlevel 1 exit /b 11
$dump "$prefix-noop.json"
$activate
if errorlevel 1 exit /b 12
$dump "$prefix-active.json"
$activate
if errorlevel 1 exit /b 13
$dump "$prefix-twice.json"
winuxcmd.exe echo activation-probe
if errorlevel 1 exit /b 14
cmd /d /c call "$isolated" "$prefix-child"
if errorlevel 1 exit /b 15
set "PATH=%PATH%;C:\user-edit-after-activation"
call "$scripts\deactivate-workspace.cmd"
if errorlevel 1 exit /b 16
$dump "$prefix-after.json"
call "$scripts\deactivate-workspace.cmd"
if errorlevel 1 exit /b 17
$dump "$prefix-after-twice.json"
exit /b 0
"@
            $batchPath = Join-Path $tempRoot "cmd-test.cmd"
            [IO.File]::WriteAllText($batchPath, ($batch -replace "`r?`n", "`r`n"), [Text.Encoding]::ASCII)
            # A fresh CMD child; its seed contains characters batch parsers often corrupt.
            $savedPath = $env:PATH
            $savedHome = $env:WINUXCMD_HOME
            try {
                $env:PATH += ';;C:\literal%PATH%!bang^caret&and (paren)\中文;'
                $env:WINUXCMD_HOME = 'prior home; ! % ^ &'
                $output = & $env:ComSpec /d "/v:$delayed" /c $batchPath 2>&1
                $output | ForEach-Object { Write-Host $_ }
                if ($LASTEXITCODE -ne 0) { throw "CMD $mode /v:$delayed failed: $LASTEXITCODE" }
            } finally {
                $env:PATH = $savedPath
                $env:WINUXCMD_HOME = $savedHome
            }
            foreach ($pair in @(@("before", "noop"), @("active", "twice"), @("before", "after"), @("before", "after-twice"), @("child-before", "child-after"))) {
                $left = [IO.File]::ReadAllBytes("$prefix-$($pair[0]).json")
                $right = [IO.File]::ReadAllBytes("$prefix-$($pair[1]).json")
                if ([Convert]::ToBase64String($left) -cne [Convert]::ToBase64String($right)) {
                    throw "CMD $mode /v:$delayed byte diff: $($pair -join ' / ')"
                }
            }
            $passed += 7
            Write-Host "PASS CMD $mode /v:$delayed : 7 checks; complete environment byte-identical"
        }
    }
    Write-Host "PASS: $passed lifecycle checks"
} finally {
    if ($EvidenceDir) { Copy-Item -Path "$tempRoot\*.json" -Destination $EvidenceDir -Force }
    Remove-Item -LiteralPath $tempRoot -Recurse -Force -ErrorAction SilentlyContinue
}
