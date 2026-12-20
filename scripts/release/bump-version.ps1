<#
.SYNOPSIS
    WinuxCmd version-surface bump -- the single owner of the product version.
.DESCRIPTION
    Updates every surface that carries the WinuxCmd version, asserts
    every edit really landed, and greps the tree for the old version
    before returning:

      1. PROJECT_VERSION -- the authoritative source. CMake
         (cmake/ReadVersionFile.cmake), the installer and the
         pre-commit hook all read it; nothing else may spell the
         product version.
      2. src/commands/wpm.cpp -- the embedded wpm index date stamps
         ("version": "builtin-YYYY.MM.DD" and "updated": "YYYY-MM-DD"),
         refreshed to today. These are date stamps, not the product
         version.

    A pattern that no longer matches is a hard failure, never a
    silent no-op: the previous inline copy of step 2 (in
    scripts/release.ps1) also carried a regex for a "WinuxCmd core
    command set" entry in the embedded index, and that entry had
    ceased to exist when the package index moved to wpm-source --
    the regex silently did nothing for several releases.

    Failures THROW instead of calling exit, so scripts/release.ps1
    can delegate to this script with & and still abort the release;
    run standalone, a throw under pwsh -File exits non-zero.

    The closing grep uses git grep over the tracked tree. Hits for
    the old version fail the bump unless the path is excluded below
    (CHANGELOG.md history) or passed via -AllowOldVersionIn with a
    reason recorded in the bump PR.
.EXAMPLE
    pwsh scripts/release/bump-version.ps1 -Version 1.2.10
#>

param(
    [Parameter(Mandatory=$true)]
    [string]$Version,

    [Parameter(Mandatory=$false)]
    [string[]]$AllowOldVersionIn = @()
)

$ErrorActionPreference = "Stop"
if (Get-Variable -Name PSNativeCommandUseErrorActionPreference -ErrorAction SilentlyContinue) {
    $PSNativeCommandUseErrorActionPreference = $false
}

if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Invalid version format '$Version'. Use semantic versioning (e.g., 1.2.10)"
}

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$projectVersionPath = Join-Path $repoRoot "PROJECT_VERSION"
$wpmPath = Join-Path $repoRoot "src\commands\wpm.cpp"

$oldVersion = (Get-Content -Path $projectVersionPath -Raw).Trim()
if ($oldVersion -notmatch '^\d+\.\d+\.\d+$') {
    throw "PROJECT_VERSION does not hold a bare X.Y.Z version: '$oldVersion'"
}
Write-Host "Bump WinuxCmd $oldVersion -> $Version"

# 1. PROJECT_VERSION (same encoding contract as the old inline code).
Set-Content -Path $projectVersionPath -Value $Version -Encoding ascii -NoNewline
if ((Get-Content -Path $projectVersionPath -Raw).Trim() -ne $Version) {
    throw "PROJECT_VERSION did not read back as $Version"
}
Write-Host "  Updated PROJECT_VERSION"

# 2. wpm.cpp builtin-index date stamps. Each pattern must match
#    exactly once before it is replaced; zero or 2+ matches throw.
$releaseDate = Get-Date -Format "yyyy-MM-dd"
$builtinIndexVersion = "builtin-" + $releaseDate.Replace("-", ".")
$wpm = Get-Content -Path $wpmPath -Raw
$stampPatterns = @(
    @{ Pattern = '"version": "builtin-\d{4}\.\d{2}\.\d{2}"'; Replacement = "`"version`": `"$builtinIndexVersion`"" },
    @{ Pattern = '"updated": "\d{4}-\d{2}-\d{2}"';          Replacement = "`"updated`": `"$releaseDate`"" }
)
foreach ($stamp in $stampPatterns) {
    $matches = [regex]::Matches($wpm, $stamp.Pattern)
    if ($matches.Count -ne 1) {
        throw "wpm.cpp: pattern $($stamp.Pattern) matched $($matches.Count) times (expected 1); refusing a silent no-op"
    }
    $wpm = $wpm -replace $stamp.Pattern, $stamp.Replacement
}
Set-Content -Path $wpmPath -Value $wpm -Encoding utf8 -NoNewline
Write-Host "  Updated WPM builtin index metadata ($builtinIndexVersion)"

# 3. Self-check: the old version must not survive outside the
#    exclusions. Skipped when old == new (a same-day re-run).
if ($oldVersion -ne $Version) {
    $grepArgs = @("-C", $repoRoot, "grep", "-n", "-F", "--", $oldVersion, "--", ".", ":!CHANGELOG.md", ":!scripts/release/bump-version.ps1")
    foreach ($allowed in $AllowOldVersionIn) {
        $grepArgs += ":!$allowed"
    }
    $hits = & git @grepArgs 2>$null
    if ($LASTEXITCODE -eq 0 -and $hits) {
        Write-Host "Old version $oldVersion still present:"
        $hits | ForEach-Object { Write-Host "  $_" }
        throw "bump incomplete: old version $oldVersion remains outside the exclusions (record legitimate history via -AllowOldVersionIn in the bump PR)"
    }
    Write-Host "  Self-check: no stray $oldVersion outside the exclusions"
}

Write-Host "OK: WinuxCmd $oldVersion -> $Version"
