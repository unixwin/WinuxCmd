# Run manually with powershell.exe -NoProfile -File tests\scripts\winux_activate_user_path_test.ps1
# -PortableSmoke only exercises cases independent of Windows path normalization.
param([switch]$PortableSmoke)

$ErrorActionPreference = "Stop"
$windowsHost = [Environment]::OSVersion.Platform -eq "Win32NT"
if (-not $windowsHost -and -not $PortableSmoke) {
    throw "Full PATH tests require Windows. Use -PortableSmoke for the in-memory smoke test."
}

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..\..")).Path
$sourceScript = Join-Path $repoRoot "scripts\winux-activate.ps1"
$tokens = $errors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile($sourceScript, [ref]$tokens, [ref]$errors)
if ($errors.Count) { throw $errors[0] }
$functions = @($ast.FindAll({
    param($node)
    $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
        $node.Name -eq "Update-UserPathEntry"
}, $true))
if ($functions.Count -ne 1) { throw "Expected exactly one Update-UserPathEntry." }

# Never source the installer. Fail closed if the function changes, so a new
# environment access cannot silently reach the real user PATH. Review the
# three substitutions below before refreshing this LF-normalized digest.
$body = $functions[0].Extent.Text.Replace([string][char]13, "")
$sha = [Security.Cryptography.SHA256]::Create()
try {
    $digest = [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($body))).Replace("-", "")
}
finally {
    $sha.Dispose()
}
if ($digest -ne "5de154a3c43649d5ce980d1c7d5e415b016ef96389ccbc1c34b7830969608d2e") {
    throw "Unexpected Update-UserPathEntry digest $digest. Review the mocks before running."
}
$body = $body.Replace('[System.Environment]::GetEnvironmentVariable("PATH", "User")', '$store.Path')
$body = $body.Replace('[System.Environment]::SetEnvironmentVariable("PATH", ($updated -join ";"), "User")',
    '$store.Path = ($updated -join ";"); $store.Writes++')
$body = $body.Replace('[System.IO.Path]::GetTempPath()', '$fixtureTemp')
if ($body -match 'Environment|GetTempPath|\$env:') { throw "Unmocked environment access." }
. ([scriptblock]::Create($body))

$store = @{ Path = $null; Writes = 0 }
function Assert-PathUpdate([string]$Label, [string]$Bin, [bool]$Present, [string]$Expected) {
    $before = $store.Writes
    Update-UserPathEntry -BinDir $Bin -Present $Present
    if ($store.Writes -ne ($before + 1) -or $store.Path -cne $Expected) {
        throw "$Label failed. Expected [$Expected], got [$($store.Path)]"
    }
    Write-Output "PASS $Label"
}

$temp = [IO.Path]::GetTempPath()
if ($windowsHost -and ($temp -notmatch '^[A-Za-z]:[\\/]' -or
    [IO.DriveInfo]::new([IO.Path]::GetPathRoot($temp)).DriveType -ne "Fixed")) {
    throw "Use a local fixed drive for the temporary directory."
}
$root = Join-Path $temp ("winux-activate-path-" + [guid]::NewGuid().ToString("N"))
$null = New-Item -ItemType Directory -Path $root
try {
    $fixtureTemp = Join-Path $root "temp"
    $null = New-Item -ItemType Directory -Path $fixtureTemp
    Assert-PathUpdate "empty PATH" "bin" $true "bin"
    $store.Path = "bin;BIN/;.;C:;C:relative;\rooted;other"
    Assert-PathUpdate "relative install" "bin" $true "bin;.;C:;C:relative;\rooted;other"
    Assert-PathUpdate "relative uninstall" "bin" $false ".;C:;C:relative;\rooted;other"
    if ($PortableSmoke) {
        Write-Output "Smoke only. Windows normalization and pruning checks skipped."
        return
    }

    $bin = Join-Path $root "program files\bin"
    $null = New-Item -ItemType Directory -Path "$fixtureTemp\wct-live\bin" -Force
    $keep = @(
        "$fixtureTemp\wct-live\bin", "$fixtureTemp\other\bin",
        "$fixtureTemp\wct-escape\..\..\wct-outside", "$fixtureTemp-sibling\wct-dead",
        "$fixtureTemp\child\wct-dead", "wct-relative\bin", "C:", "C:relative", "\rooted", "."
    )
    $remove = @(
        "$fixtureTemp\wct-dead", "$fixtureTemp\WCT-missing\bin", "$fixtureTemp\wct-live\missing",
        ($bin.ToUpperInvariant() + "\"), "$bin\.", $bin.Replace("\", "/")
    )
    $store.Path = ($remove + $keep) -join ";"
    $installed = (@($bin) + $keep) -join ";"
    Assert-PathUpdate "install and prune" $bin $true $installed
    Assert-PathUpdate "repeat install" $bin $true $installed
    Assert-PathUpdate "uninstall" $bin $false ($keep -join ";")
    Assert-PathUpdate "repeat uninstall" $bin $false ($keep -join ";")
    $store.Path = "C:;C:\;C:/;C:relative"
    Assert-PathUpdate "drive root vs drive-relative" "C:\" $false "C:;C:relative"
    $absolute = [IO.Path]::GetFullPath("bin")
    $store.Path = "$absolute;bin"
    Assert-PathUpdate "relative bin preserves absolute entry" "bin" $false $absolute
    Write-Output "PASS $($store.Writes) in-memory PATH checks."
}
finally {
    Remove-Item -LiteralPath $root -Recurse -Force
}
