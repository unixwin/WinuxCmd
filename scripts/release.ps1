<#
.SYNOPSIS
    WinuxCmd One-Click Release Script
.DESCRIPTION
    Updates version numbers in all files and pushes to GitHub
#>

param(
    [Parameter(Mandatory=$true)]
    [string]$Version,

    [Parameter(Mandatory=$false)]
    [string]$CommitMessage = "release: version $Version",

    [Parameter(Mandatory=$false)]
    [switch]$SkipCommit,

    [Parameter(Mandatory=$false)]
    [switch]$PrepareOnly,

    [Parameter(Mandatory=$false)]
    [switch]$PullRequestFlow,

    [Parameter(Mandatory=$false)]
    [string]$BaseBranch = "main",

    [Parameter(Mandatory=$false)]
    [string]$ReleaseBranch = "",

    [Parameter(Mandatory=$false)]
    [switch]$CleanupOldRemoteBranches
)

$ErrorActionPreference = "Stop"
if (Get-Variable -Name PSNativeCommandUseErrorActionPreference -ErrorAction SilentlyContinue) {
    $PSNativeCommandUseErrorActionPreference = $true
}

function Write-Color {
    param($Color, $Text)
    $Colors = @{
        Green  = "[OK]"
        Yellow = "[INFO]"
        Red    = "[ERROR]"
        Blue   = "[NOTE]"
        Cyan   = "[INFO]"
    }
    Write-Host "$($Colors[$Color]) $Text"
}

Write-Color "Cyan" "WinuxCmd One-Click Release Script"
Write-Color "Cyan" "================================"
Write-Host ""

# Validate version format
if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    Write-Color "Red" "Invalid version format. Use semantic versioning (e.g., 0.4.5)"
    exit 1
}

Write-Color "Yellow" "Version: $Version"
Write-Host ""

if ($ReleaseBranch) {
    Write-Color "Yellow" "Preparing release branch $ReleaseBranch from $BaseBranch..."
    git fetch origin $BaseBranch --prune
    $currentBranch = (git branch --show-current).Trim()
    if (-not $currentBranch) {
        Write-Color "Red" "Cannot determine current git branch"
        exit 1
    }
    if ($currentBranch -ne $ReleaseBranch) {
        $localBranchExists = git branch --list $ReleaseBranch
        if ($localBranchExists) {
            git switch $ReleaseBranch
        } else {
            $pendingChanges = git status --short
            if ($pendingChanges) {
                Write-Color "Yellow" "  Preserving pending working tree changes on new release branch"
                git switch -c $ReleaseBranch
            } else {
                git switch -c $ReleaseBranch "origin/$BaseBranch"
            }
        }
    }
    $currentBranch = (git branch --show-current).Trim()
    if ($currentBranch -ne $ReleaseBranch) {
        Write-Color "Red" "Expected to be on $ReleaseBranch, but current branch is $currentBranch"
        exit 1
    }
    Write-Color "Green" "  On release branch $ReleaseBranch"
    Write-Host ""
}

# Update version sources. The surfaces themselves (PROJECT_VERSION and
# the wpm.cpp builtin-index date stamps) are owned by
# scripts/release/bump-version.ps1, which asserts every edit landed and
# greps the tree for the old version before returning; this script
# keeps only the branch/commit/tag flow. The old inline block also
# carried a regex for a "WinuxCmd core command set" entry in the
# embedded wpm index; that entry no longer exists (the embedded index
# ships an empty packages array since the index moved to wpm-source),
# so the regex had been silently doing nothing.
Write-Color "Yellow" "Updating version metadata..."
& (Join-Path $PSScriptRoot "release\bump-version.ps1") -Version $Version
Write-Color "Green" "  Updated PROJECT_VERSION and WPM builtin metadata"

Write-Host ""

# Check git status
$gitStatus = git status --short
if (-not $gitStatus) {
    if (-not ($PullRequestFlow -and $SkipCommit)) {
        Write-Color "Yellow" "No changes detected. Files already at version $Version"
        exit 0
    }

    Write-Color "Yellow" "No uncommitted changes detected; continuing PR flow from existing branch commit"
    Write-Host ""
}

if ($PrepareOnly) {
    Write-Color "Yellow" "Prepare-only mode: version metadata updated; skipping commit, push, and tag"
    exit 0
}

Write-Color "Yellow" "Git changes detected:"
Write-Host $gitStatus
Write-Host ""

# Commit changes
if (-not $SkipCommit) {
    Write-Color "Yellow" "Committing changes..."
    git add -A
    git commit -m $CommitMessage
    Write-Color "Green" "  Committed successfully"
    Write-Host ""
} else {
    Write-Color "Yellow" "Skipping commit (--SkipCommit specified)"
    Write-Host ""
}

if ($PullRequestFlow) {
    $currentBranch = (git branch --show-current).Trim()
    if (-not $currentBranch) {
        Write-Color "Red" "Cannot determine current git branch"
        exit 1
    }
    if ($currentBranch -eq $BaseBranch) {
        Write-Color "Red" "PullRequestFlow must run from a release/fix branch, not $BaseBranch"
        exit 1
    }

    $tagName = "v$Version"

    Write-Color "Yellow" "Pushing branch $currentBranch..."
    git push -u origin $currentBranch
    Write-Color "Green" "  Branch pushed"
    Write-Host ""

    Write-Color "Yellow" "Creating or reusing pull request into $BaseBranch..."
    $existingJson = gh pr list --head $currentBranch --base $BaseBranch --state open --json number,url
    $existing = @()
    if ($existingJson) {
        $parsedExisting = $existingJson | ConvertFrom-Json
        if ($null -ne $parsedExisting) {
            $existing = @($parsedExisting)
        }
    }
    if ($existing.Count -gt 0) {
        $prNumber = $existing[0].number
        $prUrl = $existing[0].url
        Write-Color "Green" "  Reusing PR #${prNumber}: $prUrl"
    } else {
        $bodyPath = Join-Path ([System.IO.Path]::GetTempPath()) "winuxcmd-release-$Version-pr.md"
        Set-Content -Path $bodyPath -Encoding utf8 -Value @"
## Summary
- Release WinuxCmd $Version
- Update PROJECT_VERSION and WPM builtin metadata

## Verification
- Run the repository test suite before merging this release PR.
"@
        $prUrl = (gh pr create --base $BaseBranch --head $currentBranch --title "Release v$Version" --body-file $bodyPath).Trim()
        Remove-Item -LiteralPath $bodyPath -Force -ErrorAction SilentlyContinue
        $prNumber = (($prUrl -split "/")[-1])
        Write-Color "Green" "  Created PR #${prNumber}: $prUrl"
    }
    Write-Host ""

    Write-Color "Yellow" "Waiting for pull request checks..."
    $oldNativeErrorPreference = $PSNativeCommandUseErrorActionPreference
    $oldErrorActionPreference = $ErrorActionPreference
    $PSNativeCommandUseErrorActionPreference = $false
    $ErrorActionPreference = "Continue"
    try {
        $checksOutput = gh pr checks $prNumber --watch --interval 10 2>&1
        $checksExitCode = $LASTEXITCODE
    } finally {
        $PSNativeCommandUseErrorActionPreference = $oldNativeErrorPreference
        $ErrorActionPreference = $oldErrorActionPreference
    }
    if ($checksExitCode -ne 0) {
        $checksText = ($checksOutput | Out-String)
        if ($checksText -match "no checks reported") {
            Write-Color "Yellow" "  No pull request checks reported; continuing"
        } else {
            Write-Host $checksText
            exit $checksExitCode
        }
    } else {
        Write-Color "Green" "  Checks completed"
    }
    Write-Host ""

    Write-Color "Yellow" "Merging PR #$prNumber..."
    gh pr merge $prNumber --merge --subject "Merge release v$Version" --body "Release v$Version"
    Write-Color "Green" "  PR merged"
    Write-Host ""

    Write-Color "Yellow" "Fetching merged $BaseBranch..."
    # The tag must land on the merge commit. A transient network error here
    # used to slip through unchecked and tag the stale local origin/$BaseBranch
    # (shipping a release built from the previous version's tree), so the fetch
    # is retried and its exit code is enforced.
    $fetchOk = $false
    for ($attempt = 1; $attempt -le 3; $attempt++) {
        # The branch first, tags separately: `--tags` fails the whole fetch when
        # a local tag disagrees with the remote (v1.0.4 did, and that aborted a
        # release after its PR had already been merged), while the branch ref
        # itself is still updated. Tag hygiene must not block a release.
        git fetch origin $BaseBranch
        if ($LASTEXITCODE -eq 0) {
            $fetchOk = $true
            break
        }
        Write-Color "Yellow" "  fetch attempt $attempt failed; retrying..."
        Start-Sleep -Seconds 3
    }
    if (-not $fetchOk) {
        Write-Color "Red" "Failed to fetch origin/$BaseBranch; refusing to tag a stale commit"
        exit 1
    }
    git fetch origin --tags --force 2>$null
    if ($LASTEXITCODE -ne 0) {
        Write-Color "Yellow" "  note: fetching tags reported conflicts; the branch ref above is what gets tagged"
    }

    # The PR merge must be visible in the fetched ref before tagging it.
    $mergeCommit = (git rev-parse "origin/$BaseBranch").Trim()
    $prMergeSha = (gh pr view $prNumber --json mergeCommit --jq '.mergeCommit.oid' 2>$null)
    if ($prMergeSha) { $prMergeSha = $prMergeSha.Trim() }
    if ($prMergeSha) {
        git merge-base --is-ancestor $prMergeSha $mergeCommit 2>$null
        if ($LASTEXITCODE -ne 0) {
            Write-Color "Red" "PR #$prNumber merge ($prMergeSha) is not in origin/$BaseBranch ($mergeCommit); refusing to tag a stale commit"
            exit 1
        }
    } else {
        Write-Color "Yellow" "  Could not resolve PR #$prNumber merge commit; tagging origin/$BaseBranch as fetched"
    }
    Write-Color "Green" "  Fetched origin/$BaseBranch at $mergeCommit"
    Write-Host ""

    $existingTag = git tag -l $tagName
    if ($existingTag) {
        Write-Color "Red" "Tag $tagName already exists locally. Refusing to overwrite."
        exit 1
    }

    Write-Color "Yellow" "Creating tag $tagName on origin/$BaseBranch..."
    git tag -a $tagName "origin/$BaseBranch" -m "Release $tagName"
    Write-Color "Green" "  Tag created"
    Write-Host ""

    Write-Color "Yellow" "Pushing tag $tagName..."
    git push origin $tagName
    if ($LASTEXITCODE -ne 0) {
        Write-Color "Red" "Failed to push tag $tagName; the release build was NOT triggered"
        exit 1
    }
    Write-Color "Green" "  Tag pushed"
    Write-Host ""

    Write-Color "Yellow" "Syncing local $BaseBranch..."
    git branch -f $BaseBranch "origin/$BaseBranch"
    git switch $BaseBranch
    Write-Color "Green" "  Local $BaseBranch is up to date"
    Write-Host ""

    if ($CleanupOldRemoteBranches) {
        Write-Color "Yellow" "Cleaning old remote branches except $BaseBranch..."
        $remoteBranches = git branch -r |
            ForEach-Object { $_.Trim() } |
            Where-Object {
                $_ -and
                $_ -ne "origin/HEAD" -and
                $_ -ne "origin/$BaseBranch" -and
                $_ -notmatch "origin/HEAD ->"
            }
        foreach ($remoteBranch in $remoteBranches) {
            $branchName = $remoteBranch -replace '^origin/', ''
            Write-Color "Yellow" "  Deleting origin/$branchName"
            git push origin --delete $branchName
        }
        git fetch origin --prune
        Write-Color "Green" "  Remote branch cleanup complete"
        Write-Host ""
    }

    Write-Color "Cyan" "================================"
    Write-Color "Green" "Release $tagName completed successfully via PR flow!"
    Write-Color "Cyan" "================================"
    exit 0
}

# Push to remote
Write-Color "Yellow" "Pushing to remote..."
git push origin main
Write-Color "Green" "  Pushed successfully"
Write-Host ""

# Create tag
Write-Color "Yellow" "Creating tag v$Version..."
git tag -a "v$Version" -m "Release v$Version"
Write-Color "Green" "  Tag created"
Write-Host ""

# Push tag
Write-Color "Yellow" "Pushing tag to remote..."
git push origin "v$Version"
Write-Color "Green" "  Tag pushed"
Write-Host ""

Write-Color "Cyan" "================================"
Write-Color "Green" "Release v$Version completed successfully!"
Write-Color "Cyan" "================================"
Write-Host ""
Write-Host "Next steps:"
Write-Host "1. Monitor GitHub Actions build: https://github.com/unixwin/WinuxCmd/actions"
Write-Host "2. Check release: https://github.com/unixwin/WinuxCmd/releases/tag/v$Version"
Write-Host ""
