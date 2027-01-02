# SPDX-License-Identifier: AGPL-3.0-only
#Requires -Version 7.2

# Workflow #453 P4 (since 0.12.205): fetches, for the install walk (Test-InstallWalk.ps1), the
# release an installation has before it is upgraded to the commit -SourceSha: the published release
# of -Repository with the highest vX.Y.Z whose commit that commit descends from. A release beside
# the commit's history (published after its branch was cut) is passed over: going to an older build
# is no upgrade. -OutputPath, which must not exist, then holds the release as a person's downloader
# leaves it: both zips, SHA256SUMS and release-facts.json with the sizes and digests the release's
# assets have.
#
# Prints one JSON line {found, tag, commit, dir, reason}. `found` is false when the release cannot
# be had (`reason` says why: the release list or the history not read, no earlier release, a
# download that failed, each after -Attempts tries, and a try that takes too long has failed): the
# caller says aloud that it walked no upgrade. Files that came and are not the release's are no such
# case: the script fails.
# Needs gh with a token that reads the repository (GH_TOKEN). Diagnostics are host lines.

[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [string] $Repository,
    [Parameter(Mandatory)]
    [string] $SourceSha,
    [Parameter(Mandatory)]
    [string] $OutputPath,
    [ValidateRange(1, 10)]
    [int] $Attempts = 3
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$PSNativeCommandUseErrorActionPreference = $false

# The longest one try of a gh command may take; then it is ended and has failed. A network that hangs
# thus ends in `found: false` and not in the limit of the step that runs this script (15 minutes in
# the Windows exact-SHA build), which would fail the build. Why 60 s: the longest command, the
# download of some 130 MB, needs a few seconds on the runner and fits at 2.2 MB/s; and four commands
# (the list, two comparisons, the download) that all need their whole third try end within 14
# minutes, 4 × (3 × 60 s + 30 s between the tries).
$GhTryTimeoutSeconds = 60

if ($SourceSha -cnotmatch '\A[0-9a-f]{40}\z') {
    throw "previous_release_failed: -SourceSha is not 40 lowercase hexadecimal digits: $SourceSha"
}
$OutputPath = [IO.Path]::GetFullPath($OutputPath)
if (Test-Path -LiteralPath $OutputPath) {
    throw "previous_release_failed: $OutputPath exists already"
}
New-Item -ItemType Directory -Path $OutputPath | Out-Null

# The output of one gh command, tried again after 10 s, 20 s, …; $null when every try failed. Each
# try writes files of its own, so that none waits for what an ended one still holds.
$script:GhTries = 0
function Invoke-Gh {
    param([Parameter(Mandatory)][string[]] $Arguments)
    $words = foreach ($argument in $Arguments) {
        $argument -cmatch '\s' ? "`"$argument`"" : $argument
    }
    for ($attempt = 1; $attempt -le $Attempts; $attempt++) {
        if ($attempt -gt 1) {
            Start-Sleep -Seconds (10 * ($attempt - 1))
        }
        $script:GhTries++
        $outputFile = "$OutputPath.gh-$($script:GhTries).out.log"
        $errorFile = "$OutputPath.gh-$($script:GhTries).err.log"
        $process = Start-Process -FilePath gh -ArgumentList $words -NoNewWindow -PassThru `
            -RedirectStandardOutput $outputFile -RedirectStandardError $errorFile
        $null = $process.Handle
        if (-not $process.WaitForExit($GhTryTimeoutSeconds * 1000)) {
            $process.Kill()
            Write-Host "previous release: gh $($Arguments -join ' ') did not end within $GhTryTimeoutSeconds s and was ended (try $attempt of $Attempts)"
            continue
        }
        $exit = $process.ExitCode
        if ($exit -eq 0) {
            return [IO.File]::ReadAllText($outputFile)
        }
        $detail = ([IO.File]::ReadAllText($errorFile) -replace '\s+', ' ').Trim()
        Write-Host "previous release: gh $($Arguments -join ' ') exited $exit (try $attempt of $Attempts): $detail"
    }
    return $null
}

function Write-Result {
    param([bool] $Found, [string] $Tag, [string] $Commit, [string] $Reason)
    [ordered]@{
        found = $Found
        tag = $Tag
        commit = $Commit
        dir = $Found ? $OutputPath : ''
        reason = $Reason
    } | ConvertTo-Json -Compress
}

$listed = Invoke-Gh @('api', "repos/$Repository/releases?per_page=30")
if ($null -eq $listed) {
    Write-Result -Found $false -Reason "the releases of $Repository could not be listed"
    return
}
$releases = @($listed | ConvertFrom-Json -AsHashtable |
    ForEach-Object { $_ } |
    Where-Object { -not $_['draft'] -and [string]$_['tag_name'] -cmatch '\Av(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\z' } |
    Sort-Object -Descending -Property { [version]([string]$_['tag_name']).Substring(1) })

$chosen = $null
foreach ($release in $releases) {
    $tag = [string]$release['tag_name']
    $runtime = @($release['assets'] | Where-Object { [string]$_['name'] -cmatch '\Aactingcommand-runtime-[0-9a-f]{40}\.zip\z' })
    if ($runtime.Count -ne 1) {
        Write-Host "previous release: $tag carries no Runtime zip of one commit, passed over"
        continue
    }
    $commit = ([string]$runtime[0]['name']).Substring('actingcommand-runtime-'.Length, 40)
    $status = Invoke-Gh @('api', "repos/$Repository/compare/$commit...$SourceSha", '--jq', '.status')
    if ($null -eq $status) {
        Write-Result -Found $false -Reason "the history between $tag and $SourceSha could not be read"
        return
    }
    Write-Host "previous release: $SourceSha compared with $tag ($commit): $($status.Trim())"
    if ($status.Trim() -ceq 'ahead') {
        $chosen = $release
        break
    }
}
if ($null -eq $chosen) {
    Write-Result -Found $false -Reason "no published release that $SourceSha descends from"
    return
}

$tag = [string]$chosen['tag_name']
$names = @("actingcommand-runtime-$commit.zip", "actingcommand-tools-$commit.zip", 'SHA256SUMS')
$assets = foreach ($name in $names) {
    $asset = @($chosen['assets'] | Where-Object { [string]$_['name'] -ceq $name })
    if ($asset.Count -ne 1 -or [string]$asset[0]['digest'] -cnotmatch '\Asha256:[0-9a-f]{64}\z') {
        throw "previous_release_failed: release $tag lists no single $name with a SHA-256 digest"
    }
    [ordered]@{ name = $name; size = [long]$asset[0]['size']; digest = [string]$asset[0]['digest'] }
}
$download = @('release', 'download', $tag, '--repo', $Repository, '--dir', $OutputPath, '--clobber')
foreach ($name in $names) {
    $download += @('--pattern', $name)
}
if ($null -eq (Invoke-Gh $download)) {
    Write-Result -Found $false -Reason "the files of release $tag could not be downloaded"
    return
}
foreach ($asset in $assets) {
    $path = Join-Path $OutputPath $asset.name
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "previous_release_failed: the download of release $tag left no $($asset.name)"
    }
    $size = (Get-Item -LiteralPath $path).Length
    $digest = 'sha256:' + (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($size -ne $asset.size -or $digest -cne $asset.digest) {
        throw "previous_release_failed: $($asset.name) of release $tag came as $size bytes $digest, the release says $($asset.size) bytes $($asset.digest)"
    }
}
$facts = [ordered]@{
    schema_version = 'actingcommand.release-facts.v1'
    repository = $Repository
    tag = $tag
    commit = $commit
    prerelease = [bool]$chosen['prerelease']
    assets = @($assets)
}
[IO.File]::WriteAllText(
    (Join-Path $OutputPath 'release-facts.json'),
    "$($facts | ConvertTo-Json -Depth 5)`n",
    [Text.UTF8Encoding]::new($false)
)
Write-Host "previous release: $tag ($commit) fetched and checked against its digests"
Write-Result -Found $true -Tag $tag -Commit $commit
