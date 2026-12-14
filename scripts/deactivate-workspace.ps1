<#
.SYNOPSIS
Restore the state saved by WinuxCmd activation in this PowerShell session.
.DESCRIPTION
Without a prior activation this is a successful no-op. Profiles, registry and
shared workspace hardlinks are never changed. PATH is restored verbatim from
the snapshot, including when PATH was edited after activation.
#>
[CmdletBinding()]
param([switch]$Quiet)

& (Join-Path $PSScriptRoot "winux.ps1") -Action deactivate -Quiet:$Quiet
