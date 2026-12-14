<#
.SYNOPSIS
Activate WinuxCmd for the current PowerShell session only.
.DESCRIPTION
Creates .winuxcmd/bin hardlinks if needed. Saves PATH, WINUXCMD_HOME, aliases
and encodings for deactivate-workspace.ps1; never edits profiles or registry.
#>
[CmdletBinding()]
param(
    [string]$Root,
    [string]$WinuxCmdPath,
    [switch]$Force,
    [switch]$Quiet
)

# Run in a script scope even when a profile dot-sources this entry point.
& {
    $ErrorActionPreference = "Stop"
    $rootPath = if ([string]::IsNullOrWhiteSpace($Root)) {
        (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
    } else {
        (Resolve-Path -LiteralPath $Root).Path
    }
    if (-not (Get-Variable WinuxSessionState -Scope Global -ErrorAction SilentlyContinue)) {
        & (Join-Path $PSScriptRoot "setup-workspace-bin.ps1") -Root $rootPath -WinuxCmdPath $WinuxCmdPath -Force:$Force -Quiet:$Quiet
    }
    & (Join-Path $PSScriptRoot "winux.ps1") -Action activate -BinDir (Join-Path $rootPath ".winuxcmd\bin") -Workspace -Quiet:$Quiet
}
