<#
.SYNOPSIS
WinuxCmd session activation, with exact in-process rollback.
.DESCRIPTION
Session actions never change profiles or the persisted environment. Workspace
hardlinks are a shared build artifact; deactivate leaves them in place.
#>
[CmdletBinding()]
param(
    [ValidateSet("activate", "deactivate", "status", "list")]
    [string]$Action = "activate",
    [string]$BinDir,
    [switch]$Workspace,
    [switch]$Quiet,
    [ValidateSet("activate", "deactivate", "status", "list")]
    [string]$CmdAction,
    [Alias("Root")][string]$WorkspaceRoot,
    [string]$WinuxCmdPath,
    [switch]$Force,
    [switch]$CmdDelayedExpansion
)

$ErrorActionPreference = "Stop"
if ([string]::IsNullOrWhiteSpace($BinDir)) { $BinDir = $PSScriptRoot }

# Stable script message keys; English is the built-in fallback.
$messages = @{
    "script.activation.active" = "WinuxCmd activation is active for this shell."
    "script.activation.already_active" = "WinuxCmd is already active in this shell; deactivate before switching installations."
    "script.activation.inactive" = "WinuxCmd is not active in this shell; nothing to restore."
    "script.activation.restored" = "WinuxCmd deactivated; the saved shell state was restored."
}

function Get-AvailableCommands {
    $commands = [ordered]@{}
    foreach ($exe in Get-ChildItem -LiteralPath $BinDir -Filter "*.exe" -File -ErrorAction SilentlyContinue) {
        if ($exe.BaseName -notin @("winuxcmd", "unins000")) {
            $commands[$exe.BaseName] = $exe.Name
        }
    }
    return $commands
}

# CMD cannot receive environment changes from a child PowerShell. Emit a
# one-use batch with literal SET values instead. State belongs to the calling
# cmd.exe PID AND start time, so an inherited environment is not ownership.
if ($CmdAction) {
    $parentId = (Get-CimInstance Win32_Process -Filter "ProcessId=$PID").ParentProcessId
    # FOR /F starts an intermediate cmd.exe; its parent is the caller.
    $parentId = (Get-CimInstance Win32_Process -Filter "ProcessId=$parentId").ParentProcessId
    $parent = Get-Process -Id $parentId
    $statePath = Join-Path ([IO.Path]::GetTempPath()) ("winuxcmd-session-{0}-{1}.json" -f $parentId, $parent.StartTime.ToFileTimeUtc())
    $lines = New-Object 'System.Collections.Generic.List[string]'
    $lines.Add("@echo off")
    $lines.Add("chcp 65001 >nul")
    function Add-CmdSet {
        param([string]$Name, [AllowNull()][string]$Value)
        # Escape for batch percent expansion and CMD metacharacter parsing.
        $escaped = $Value -replace '%', '%%'
        if ($CmdDelayedExpansion) {
            $escaped = $escaped -replace '\^', '^^^^' -replace '!', '^^!'
            $escaped = $escaped -replace '([&|<>()"])', '^$1'
        } else {
            $escaped = $escaped -replace '([\^&|<>()"])', '^$1'
        }
        $lines.Add("set $Name=$escaped")
    }
    switch ($CmdAction) {
        "activate" {
            if (Test-Path -LiteralPath $statePath) {
                $lines.Add("echo $($messages['script.activation.already_active'])")
            } else {
                $names = @("PATH")
                if ($WorkspaceRoot) {
                    $WorkspaceRoot = (Resolve-Path -LiteralPath $WorkspaceRoot).Path
                    & (Join-Path $PSScriptRoot "setup-workspace-bin.ps1") -Root $WorkspaceRoot -WinuxCmdPath $WinuxCmdPath -Force:$Force -Quiet
                    $BinDir = Join-Path $WorkspaceRoot ".winuxcmd\bin"
                    $names += "WINUXCMD_HOME"
                } elseif (-not (Test-Path -LiteralPath (Join-Path $BinDir "winuxcmd.exe"))) {
                    throw "winuxcmd.exe not found: $BinDir"
                }
                $saved = @{}
                foreach ($name in $names) {
                    $saved[$name] = [Environment]::GetEnvironmentVariable($name, "Process")
                }
                $saved | ConvertTo-Json | Set-Content -LiteralPath $statePath -Encoding UTF8
                if (($env:PATH -split ';') -notcontains $BinDir) {
                    Add-CmdSet "PATH" "$BinDir;$env:PATH"
                }
                if ($WorkspaceRoot) { Add-CmdSet "WINUXCMD_HOME" $BinDir }
                $lines.Add("echo $($messages['script.activation.active'])")
            }
        }
        "deactivate" {
            if (Test-Path -LiteralPath $statePath) {
                $saved = Get-Content -LiteralPath $statePath -Raw | ConvertFrom-Json
                foreach ($property in $saved.PSObject.Properties) {
                    Add-CmdSet $property.Name $property.Value
                }
                Remove-Item -LiteralPath $statePath -Force
                $lines.Add("echo $($messages['script.activation.restored'])")
            } else {
                $lines.Add("echo $($messages['script.activation.inactive'])")
            }
        }
        "status" {
            $key = if (Test-Path -LiteralPath $statePath) { "script.activation.active" } else { "script.activation.inactive" }
            $lines.Add("echo $($messages[$key])")
        }
        "list" {
            foreach ($name in (Get-AvailableCommands).Keys) { $lines.Add("echo $name") }
        }
    }
    $batchPath = Join-Path ([IO.Path]::GetTempPath()) ("winuxcmd-env-" + [guid]::NewGuid().ToString("N") + ".cmd")
    $lines.Add("chcp $([Console]::OutputEncoding.CodePage) >nul")
    $lines.Add('(goto) 2>nul & del "%~f0" & exit /b 0')
    # SET lines may contain characters outside the original OEM code page.
    # Switch only while reading this UTF-8 batch, then restore that code page.
    [IO.File]::WriteAllLines($batchPath, $lines, (New-Object Text.UTF8Encoding $false))
    Write-Output $batchPath
    return
}

$state = Get-Variable -Name WinuxSessionState -Scope Global -ValueOnly -ErrorAction SilentlyContinue
switch ($Action) {
    "activate" {
        if ($state) {
            if (-not $Quiet) { Write-Host $messages['script.activation.already_active'] }
            return
        }
        $aliases = if ($Workspace) {
            @("ls", "cat", "cp", "mv", "rm", "man", "pwd", "echo", "sort", "sleep", "tee", "clear", "kill")
        } else {
            @("cat", "clear", "diff", "group", "kill", "ls", "mv", "ps", "pwd", "rm", "rmdir", "sleep", "sort", "tee", "type", "man")
        }
        $names = if ($Workspace) { @("PATH", "WINUXCMD_HOME") } else { @("PATH", "WINUX_SHELL_GLOB") }
        $state = @{ Environment = @{}; Aliases = @{}; Workspace = [bool]$Workspace }
        foreach ($name in $names) {
            $state.Environment[$name] = [Environment]::GetEnvironmentVariable($name, "Process")
        }
        if ($Workspace) {
            $state.InputEncoding = [Console]::InputEncoding
            $state.ConsoleEncoding = [Console]::OutputEncoding
            $state.OutputEncoding = $global:OutputEncoding
        }
        $commandMap = Get-AvailableCommands
        foreach ($name in $aliases) {
            if (-not $commandMap.Contains($name)) { continue }
            $alias = Get-Alias -Name $name -Scope Global -ErrorAction SilentlyContinue
            # Constant aliases cannot be changed or restored; leave them alone.
            if ($alias -and ($alias.Options -band [Management.Automation.ScopedItemOptions]::Constant)) { continue }
            $state.Aliases[$name] = if ($alias) {
                @{ Definition = $alias.Definition; Options = $alias.Options; Description = $alias.Description }
            } else { $null }
        }
        $global:WinuxSessionState = $state
        foreach ($name in $state.Aliases.Keys) {
            $alias = $state.Aliases[$name]
            $options = if ($alias) { $alias.Options } else { [Management.Automation.ScopedItemOptions]::None }
            Set-Alias -Name $name -Value (Join-Path $BinDir $commandMap[$name]) -Scope Global -Option $options -Force
        }
        if (($env:PATH -split ';') -notcontains $BinDir) { $env:PATH = "$BinDir;$env:PATH" }
        if ($Workspace) {
            $env:WINUXCMD_HOME = $BinDir
            $utf8 = New-Object System.Text.UTF8Encoding $false
            [Console]::InputEncoding = $utf8
            [Console]::OutputEncoding = $utf8
            $global:OutputEncoding = $utf8
        } else {
            $env:WINUX_SHELL_GLOB = "native"
        }
        if (-not $Quiet) {
            Write-Host $messages['script.activation.active']
            Write-Host "Directory: $BinDir"
        }
    }
    "deactivate" {
        if (-not $state) {
            if (-not $Quiet) { Write-Host $messages['script.activation.inactive'] }
            return
        }
        foreach ($name in $state.Environment.Keys) {
            [Environment]::SetEnvironmentVariable($name, $state.Environment[$name], "Process")
        }
        foreach ($name in $state.Aliases.Keys) {
            $alias = $state.Aliases[$name]
            if ($alias) {
                Set-Alias -Name $name -Value $alias.Definition -Scope Global -Option $alias.Options -Description $alias.Description -Force
            } else {
                # This alias was created with Option None; removing the visible
                # item also removes the global definition in Windows PowerShell 5.1.
                Remove-Item -LiteralPath "Alias:$name" -Force -ErrorAction SilentlyContinue
            }
        }
        if ($state.Workspace) {
            [Console]::InputEncoding = $state.InputEncoding
            [Console]::OutputEncoding = $state.ConsoleEncoding
            $global:OutputEncoding = $state.OutputEncoding
        }
        Remove-Variable -Name WinuxSessionState -Scope Global
        if (-not $Quiet) { Write-Host $messages['script.activation.restored'] }
    }
    "status" {
        $key = if ($state) { "script.activation.active" } else { "script.activation.inactive" }
        Write-Host $messages[$key]
    }
    "list" {
        $commandMap = Get-AvailableCommands
        Write-Host "Available WinuxCmd Commands:" -ForegroundColor Cyan
        Write-Host "============================" -ForegroundColor Cyan
        foreach ($name in $commandMap.Keys | Sort-Object) {
            Write-Host "  $name" -ForegroundColor Yellow -NoNewline
            Write-Host " -> $($commandMap[$name])"
        }
        Write-Host ""
        Write-Host "Total: $($commandMap.Count) commands" -ForegroundColor Yellow
        Write-Host "To use these commands, run: .\winux.ps1 activate" -ForegroundColor Green
    }
}
