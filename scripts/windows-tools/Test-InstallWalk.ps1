# SPDX-License-Identifier: AGPL-3.0-only
#Requires -Version 7.2

# Workflow #453 P4 (since 0.12.205): the ways a person's installation goes, walked with the real
# programs of a build on real files, by the commands a person runs (contracts/install-cli.md). The
# Windows exact-SHA build runs it on the two packages it just staged; nothing here lays a root out
# by hand. No device: the first configuration has no instance. One walk per run (-Walk):
#
# - `new`: this build's own actinglab.exe, unpacked beside no root, builds a new root (`new`); the
#   root's program starts it (`up`) and stops it (`down`).
# - `upgrade`: a root the previous release's own `new` built, and which ran, is upgraded to this
#   build by the previous release's installer, as an installation in use is. First while it is
#   stopped, and that upgrade is undone (`undo`) and the previous release runs again; then while it
#   runs (`deploy`: stop, swap, start, checks, release), and this build runs.
# - `interrupted`: the `deploy` process is killed while it swaps the program files, twice. The first
#   time the operation is undone and the previous release runs again; the second time it is resumed
#   (`op resume`) and this build runs. This build's installer does it all, from the kept build: the
#   root's own programs are half swapped then.
#
# An upgrade is one way when this build may write a ledger revision the previous release does not read,
# which both packages' manifests say (`interfaces.speaks.ledger`). The installer takes a finished one back no more
# (contracts/install-cli.md, "An undo once the build has started"), also one of a stopped root that
# started nothing: its own check of the ledger has this build open the state root, which counts. So
# `upgrade` then asserts that the undo is refused, by that one edge and with nothing changed, and that
# this build starts and runs all the same; and it upgrades a second root of the previous release while
# that runs. `interrupted` is the same either way: an operation that was broken off before its start is
# not judged by the edges, and is undone and resumed as any other.
#
# After every step the programs on disk are held, file by file, to the manifest of the package they
# came from, the recorded live build to its commit, and the Runtime to running or being down.
# Anything else throws `install_walk_failed: …` (with the last answer, the newest journals and the
# start logs on the host), so the run is red. An interface revision the previous installer cannot
# judge makes `upgrade` red too: that upgrade does not work for a person either.

[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidateSet('new', 'upgrade', 'interrupted')]
    [string] $Walk,
    [Parameter(Mandatory)]
    [string] $Repository,
    [Parameter(Mandatory)]
    [string] $SourceSha,
    # The staged packages of this build, BUILD-MANIFEST.json included.
    [Parameter(Mandatory)]
    [string] $RuntimeArtifactDir,
    [Parameter(Mandatory)]
    [string] $ToolsArtifactDir,
    # Everything is written below it; the three walks of one build share it.
    [Parameter(Mandatory)]
    [string] $WorkRoot,
    # What Get-PreviousRelease.ps1 fetched; `upgrade` and `interrupted` need it.
    [string] $PreviousReleaseDir = ''
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

# Before anything is touched: this script really installs a Runtime and starts it, so it runs on a
# GitHub-hosted runner of GitHub Actions, which is thrown away afterwards, and nowhere else; no
# parameter says otherwise. A self-hosted runner is refused too: it may hold an installation in use.
if ($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -cne 'github-hosted') {
    throw 'install_walk_refused: this is not a GitHub-hosted runner of GitHub Actions. The script really installs a Runtime and starts it, which must not happen on a machine that may hold an installation in use. Nothing was done.'
}

Add-Type -AssemblyName System.IO.Compression.FileSystem

$WorkRoot = [IO.Path]::GetFullPath($WorkRoot)
$script:Root = Join-Path $WorkRoot "root-$Walk"
$script:Lab = Join-Path $script:Root 'tools\actinglab.exe'
$script:Answers = Join-Path $WorkRoot "answers-$Walk"
$script:Calls = 0
$script:LastAnswer = $null
$script:Builds = @{}

function Stop-Walk {
    param([Parameter(Mandatory)][string] $Message)
    throw "install_walk_failed: ${Walk}: $Message"
}

function Get-Sha256 {
    param([Parameter(Mandatory)][string] $Path)
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Read-Json {
    param([Parameter(Mandatory)][string] $Path)
    [IO.File]::ReadAllText($Path) | ConvertFrom-Json -AsHashtable
}

# The member of a parsed JSON document at a path of names; $null when one is absent. Assign it
# before counting a list: it comes as one object.
function Get-Value {
    param($Document, [Parameter(Mandatory)][string[]] $Path)
    $value = $Document
    foreach ($name in $Path) {
        if ($value -isnot [Collections.IDictionary] -or -not $value.Contains($name)) {
            return $null
        }
        $value = $value[$name]
    }
    return , $value
}

# --- The packages ---

# This build as the release workflow publishes it: both zips, SHA256SUMS and the facts file a
# downloader writes, which `deploy --dir` asks for. Made once for the three walks.
function New-ReleaseDir {
    $dir = Join-Path $WorkRoot 'release'
    $factsPath = Join-Path $dir 'release-facts.json'
    if (Test-Path -LiteralPath $factsPath -PathType Leaf) {
        return $dir
    }
    New-Item -ItemType Directory -Path $dir | Out-Null
    $sums = foreach ($package in @(
            @{ Name = "actingcommand-runtime-$SourceSha.zip"; Source = $RuntimeArtifactDir },
            @{ Name = "actingcommand-tools-$SourceSha.zip"; Source = $ToolsArtifactDir })) {
        $zip = Join-Path $dir $package.Name
        Compress-Archive -Path (Join-Path $package.Source '*') -DestinationPath $zip -CompressionLevel Fastest
        "$(Get-Sha256 $zip)  $($package.Name)"
    }
    [IO.File]::WriteAllText((Join-Path $dir 'SHA256SUMS'), (($sums -join "`n") + "`n"), [Text.UTF8Encoding]::new($false))
    $assets = @(Get-ChildItem -LiteralPath $dir -File | ForEach-Object {
            [ordered]@{ name = $_.Name; size = $_.Length; digest = "sha256:$(Get-Sha256 $_.FullName)" }
        })
    $facts = [ordered]@{
        schema_version = 'actingcommand.release-facts.v1'
        repository = $Repository
        tag = "unreleased-$($SourceSha.Substring(0, 12))"
        commit = $SourceSha
        prerelease = $true
        assets = $assets
    }
    [IO.File]::WriteAllText($factsPath, "$($facts | ConvertTo-Json -Depth 5)`n", [Text.UTF8Encoding]::new($false))
    return $dir
}

# What a root of the release in $Dir holds: its commit, each half's manifest (its own SHA-256 and
# the files it lists), and the release's actinglab.exe unpacked where no root is.
function Read-Release {
    param([Parameter(Mandatory)][string] $Name, [Parameter(Mandatory)][string] $Dir)
    $commit = [string](Read-Json (Join-Path $Dir 'release-facts.json'))['commit']
    $halves = [ordered]@{}
    foreach ($half in @('tools', 'runtime')) {
        $zip = [IO.Compression.ZipFile]::OpenRead((Join-Path $Dir "actingcommand-$half-$commit.zip"))
        try {
            $memory = [IO.MemoryStream]::new()
            $stream = $zip.GetEntry('BUILD-MANIFEST.json').Open()
            try { $stream.CopyTo($memory) } finally { $stream.Dispose() }
            $bytes = $memory.ToArray()
        }
        finally {
            $zip.Dispose()
        }
        $manifest = [Text.Encoding]::UTF8.GetString($bytes) | ConvertFrom-Json -AsHashtable
        if ([string]$manifest['commit_sha'] -cne $commit) {
            Stop-Walk "the $half zip of the $Name build is of commit $($manifest['commit_sha']), its facts say $commit"
        }
        $halves[$half] = @{
            Sha256 = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes)).ToLowerInvariant()
            Files = @($manifest['files'])
        }
        $ledger = Get-Value $manifest @('interfaces', 'speaks', 'ledger')
        if (@($ledger).Count -ne 2) {
            Stop-Walk "the $half manifest of the $Name build does not say which ledger revisions it speaks"
        }
    }
    $unpacked = Join-Path $WorkRoot "unpacked-$Name"
    if (-not (Test-Path -LiteralPath $unpacked)) {
        Expand-Archive -LiteralPath (Join-Path $Dir "actingcommand-tools-$commit.zip") -DestinationPath $unpacked
    }
    $script:Builds[$Name] = @{
        Commit = $commit
        Halves = $halves
        # The first and the last revision it reads; it writes the last.
        Ledger = @([long]$ledger[0], [long]$ledger[1])
        Dir = $Dir
        Program = Join-Path $unpacked 'actinglab.exe'
    }
    Write-Host "install walk: the $Name build is $commit, $($halves['tools'].Files.Count) Tools and $($halves['runtime'].Files.Count) Runtime files"
}

# --- The Lab's command line ---

# Starts `actinglab --json <arguments>`, its output in files: a Runtime it starts holds no pipe.
function Start-Lab {
    param([Parameter(Mandatory)][string] $Program, [Parameter(Mandatory)][string[]] $Arguments)
    $script:Calls++
    $name = '{0:d2}-{1}' -f $script:Calls, $Arguments[0]
    $script:LastAnswer = Join-Path $script:Answers "$name.json"
    $words = foreach ($argument in @('--json') + $Arguments) {
        $argument -cmatch '\s' ? "`"$argument`"" : $argument
    }
    $process = Start-Process -FilePath $Program -ArgumentList $words -NoNewWindow -PassThru `
        -RedirectStandardOutput $script:LastAnswer -RedirectStandardError "$($script:LastAnswer).err.log"
    $null = $process.Handle
    return $process
}

# Runs one command to its end and returns its one result line, parsed. Any other exit code than
# -Expected, no result line, or no end in time ends the walk.
function Invoke-Lab {
    param(
        [Parameter(Mandatory)][string] $Program,
        [Parameter(Mandatory)][string[]] $Arguments,
        [int] $Expected = 0
    )
    $shown = "actinglab $($Arguments -join ' ')"
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $process = Start-Lab $Program $Arguments
    if (-not $process.WaitForExit(600000)) {
        Stop-Process -Id $process.Id -Force -ErrorAction Continue
        Stop-Walk "$shown did not end within 10 minutes"
    }
    $exit = $process.ExitCode
    $text = [IO.File]::ReadAllText($script:LastAnswer).Trim()
    $answer = $null
    if ($text) {
        try {
            $answer = $text | ConvertFrom-Json -AsHashtable
        }
        catch {
            Stop-Walk "$shown exited $exit with a line that is no JSON: $($_.Exception.Message)"
        }
    }
    $code = Get-Value $answer @('outcome', 'code')
    Write-Host "install walk: $shown -> exit $exit, $code, $([Math]::Round($watch.Elapsed.TotalSeconds, 1)) s"
    if ($null -eq $code) {
        Stop-Walk "$shown exited $exit without a result line"
    }
    if ($exit -ne $Expected) {
        Stop-Walk "$shown exited $exit ($code), expected $Expected"
    }
    return $answer
}

# --- What has to hold ---

# The Runtime processes of the root; one whose image cannot be read counts.
function Get-Daemons {
    Get-CimInstance -ClassName Win32_Process -Filter "Name='actingcommand-actingd.exe'" |
        Where-Object { -not $_.ExecutablePath -or $_.ExecutablePath.StartsWith("$($script:Root)\", [StringComparison]::OrdinalIgnoreCase) }
}

# The root is an installation of the build $Name and of nothing else: every file the package lists,
# both manifests, the recorded live build, no operation left open.
function Assert-Installed {
    param([Parameter(Mandatory)][string] $Name)
    $build = $script:Builds[$Name]
    $checked = 0
    foreach ($half in $build.Halves.Keys) {
        $live = Join-Path $script:Root $half
        $wanted = @(@{ path = 'BUILD-MANIFEST.json'; sha256 = $build.Halves[$half].Sha256 }) + $build.Halves[$half].Files
        foreach ($file in $wanted) {
            $path = Join-Path $live ([string]$file['path'])
            if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
                Stop-Walk "$half\$($file['path']) of the $Name build is missing"
            }
            if ((Get-Sha256 $path) -cne ([string]$file['sha256']).ToLowerInvariant()) {
                Stop-Walk "$half\$($file['path']) is not the $Name build's"
            }
            $checked++
        }
    }
    $state = Read-Json (Join-Path $script:Root 'install\state.json')
    $recorded = Get-Value $state @('live', 'commit')
    if ($recorded -cne $build.Commit) {
        Stop-Walk "install\state.json records $recorded as the live build, not the $Name build $($build.Commit)"
    }
    if (Test-Path -LiteralPath (Join-Path $script:Root 'install\current.json')) {
        Stop-Walk 'install\current.json still names an unfinished operation'
    }
    Write-Host "install walk: the root is the $Name build: $checked files, the recorded commit, no operation open"
}

function Assert-Running {
    $answer = Invoke-Lab $script:Lab @('alive', '--wait', '60s')
    $daemons = @(Get-Daemons)
    if ((Get-Value $answer @('alive')) -ne $true -or $daemons.Count -ne 1) {
        Stop-Walk "the Runtime does not run as one process that answers ($($daemons.Count) processes)"
    }
}

# Down, and closed as the watchdog leaves it down.
function Assert-Stopped {
    $answer = Invoke-Lab $script:Lab @('alive')
    $code = Get-Value $answer @('outcome', 'code')
    $daemons = @(Get-Daemons)
    if ($code -cne 'watchdog_formal_close' -or $daemons.Count -ne 0) {
        Stop-Walk "the Runtime is not down by a formal close: $code, $($daemons.Count) processes"
    }
}

# The checks after a start: `up` itself ends done with a failed one, as a caveat.
function Assert-PostCheck {
    param([Parameter(Mandatory)] $Answer, [Parameter(Mandatory)][string] $What)
    $failed = Get-Value $Answer @('post_check', 'failed')
    if ($null -eq $failed) {
        Stop-Walk "$What answered no checks after its start"
    }
    if (@($failed).Count -ne 0) {
        Stop-Walk "$What started a Runtime whose checks failed: $(@($failed) -join ', ')"
    }
}

# Whether the previous release reads the newest ledger revision of this build: the installer's own edge
# `ledger previous_max_in_next`, asked of an undo.
function Test-OneWay {
    $newest = $script:Builds['this'].Ledger[1]
    $reads = $script:Builds['previous'].Ledger
    return $newest -lt $reads[0] -or $newest -gt $reads[1]
}

# The undo of the one way upgrade $Operation is refused, by the ledger's edge alone, and the root is what
# it was: this build, whole, down, no operation left open.
function Assert-UndoRefused {
    param([Parameter(Mandatory)][string] $Operation)
    $answer = Invoke-Lab $script:Lab @('undo', $Operation) -Expected 1
    $code = Get-Value $answer @('outcome', 'code')
    $refusal = Get-Value $answer @('outcome', 'values', 'install_refusal')
    if ($code -cne 'install_command_refused' -or $refusal -cne 'interface_edge') {
        Stop-Walk "the undo of a one way upgrade was refused $code $refusal, not install_command_refused interface_edge"
    }
    $edges = Get-Value $answer @('edges')
    $failed = @(@($edges) | Where-Object { $_['result'] -ceq 'fail' } | ForEach-Object { "$($_['interface']) $($_['check'])" })
    if (($failed -join ', ') -cne 'ledger previous_max_in_next') {
        Stop-Walk "the undo of a one way upgrade was refused by [$($failed -join ', ')], not by the ledger's edge alone"
    }
    Assert-Installed 'this'
    Assert-Stopped
    Write-Host "install walk: $Operation is one way, and its undo was refused with nothing changed"
}

# --- The steps of a walk ---

function New-InstalledRoot {
    param([Parameter(Mandatory)][string] $Name)
    $build = $script:Builds[$Name]
    $null = Invoke-Lab $build.Program @('new', $script:Root, '--build', $build.Dir)
    Assert-Installed $Name
    foreach ($made in @('actingd.config.json', 'state')) {
        if (-not (Test-Path -LiteralPath (Join-Path $script:Root $made))) {
            Stop-Walk "the new root has no $made"
        }
    }
}

function Start-Installed {
    $answer = Invoke-Lab $script:Lab @('up')
    Assert-PostCheck $answer 'up'
    Assert-Running
}

function Stop-Installed {
    $null = Invoke-Lab $script:Lab @('down')
    Assert-Stopped
}

# Runs the `deploy` of this build, already kept, with $Program and kills it once the first program
# file was renamed aside. Returns the operation it left unfinished. So that it can never get to the
# end first, the last file it swaps is held open without the right to rename it: an installer that
# reaches it stops there by itself, as broken off as a killed one.
function Stop-DeployHalfway {
    param([Parameter(Mandatory)][string] $Program)
    $tools = Join-Path $script:Root 'tools'
    $last = Join-Path $script:Root 'runtime\BUILD-MANIFEST.json'
    $aside = [IO.Directory]::GetFiles($tools, '*.old-*').Length
    $held = [IO.File]::Open($last, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
    try {
        $process = Start-Lab $Program @('deploy', $SourceSha)
        $deadline = [DateTime]::UtcNow.AddMinutes(10)
        while (-not $process.HasExited -and [IO.Directory]::GetFiles($tools, '*.old-*').Length -le $aside) {
            if ([DateTime]::UtcNow -ge $deadline) {
                Stop-Process -Id $process.Id -Force -ErrorAction Continue
                Stop-Walk 'deploy swapped no file within 10 minutes'
            }
            [Threading.Thread]::Sleep(1)
        }
        $ended = $process.HasExited
        if (-not $ended) {
            $process.Kill()
        }
        $process.WaitForExit()
    }
    finally {
        $held.Dispose()
    }
    $how = $ended ? "ended by itself with exit $($process.ExitCode)" : 'was killed'

    $current = Join-Path $script:Root 'install\current.json'
    if (-not (Test-Path -LiteralPath $current -PathType Leaf)) {
        Stop-Walk "the deploy $how and left no unfinished operation"
    }
    $operation = [string](Read-Json $current)['operation_id']
    $steps = (Read-Json (Join-Path $script:Root "install\operations\$operation.json"))['steps']
    $swaps = @($steps | Where-Object { $_['kind'] -ceq 'swap_file' })
    $begun = @($swaps | Where-Object { $_['state'] -cne 'planned' })
    if ($begun.Count -eq 0 -or $swaps[-1]['state'] -ceq 'done' -or $swaps[-1]['target'] -cne 'runtime/BUILD-MANIFEST.json') {
        Stop-Walk "the deploy $how, but not between its first swap and its last ($($begun.Count) of $($swaps.Count) begun)"
    }
    if (@(Get-Daemons).Count -ne 0) {
        Stop-Walk 'a Runtime runs on the half swapped root'
    }
    Write-Host "install walk: the deploy $how, $($begun.Count) of $($swaps.Count) swaps begun, $operation unfinished"

    # A person finds the operation by `op status`; no start goes on with a half swapped root.
    $status = Invoke-Lab $Program @('op', 'status')
    if ((Get-Value $status @('unfinished', 'operation_id')) -cne $operation) {
        Stop-Walk "op status does not name $operation as unfinished"
    }
    $refused = Invoke-Lab $Program @('up') -Expected 1
    $refusal = Get-Value $refused @('outcome', 'values', 'install_refusal')
    if ($refusal -cne 'operation_unfinished') {
        Stop-Walk "up on the half swapped root was refused $refusal, not operation_unfinished"
    }
    return $operation
}

function Invoke-NewWalk {
    New-InstalledRoot 'this'
    Start-Installed
    Stop-Installed
}

function Assert-ConfigUnchanged {
    param([Parameter(Mandatory)][string] $Sha256)
    if ((Get-Sha256 (Join-Path $script:Root 'actingd.config.json')) -cne $Sha256) {
        Stop-Walk 'an upgrade changed the configuration file'
    }
}

function Invoke-UpgradeWalk {
    $release = $script:Builds['this'].Dir
    New-InstalledRoot 'previous'
    Start-Installed
    Stop-Installed
    $config = Get-Sha256 (Join-Path $script:Root 'actingd.config.json')

    # Upgraded while stopped: nothing is started. Then undone by the program the upgrade put there.
    $answer = Invoke-Lab $script:Lab @('deploy', $SourceSha, '--dir', $release)
    Assert-Installed 'this'
    Assert-Stopped
    $operation = Get-Value $answer @('outcome', 'values', 'install_operation_id')
    if (Test-OneWay) {
        # It stays this build, which starts and runs on that root.
        Assert-UndoRefused ([string]$operation)
        Start-Installed
        Assert-Installed 'this'
        Stop-Installed
        Assert-ConfigUnchanged $config
        # The previous release runs on that root no more: another one of it, which ran once as well.
        $script:Root = Join-Path $WorkRoot "root-$Walk-running"
        $script:Lab = Join-Path $script:Root 'tools\actinglab.exe'
        New-InstalledRoot 'previous'
        Start-Installed
        Stop-Installed
        $config = Get-Sha256 (Join-Path $script:Root 'actingd.config.json')
    }
    else {
        $null = Invoke-Lab $script:Lab @('undo', [string]$operation)
        Assert-Installed 'previous'
        Assert-Stopped
    }

    # The previous release runs again and is upgraded while it runs.
    Start-Installed
    $answer = Invoke-Lab $script:Lab @('deploy', $SourceSha, '--dir', $release)
    if ((Get-Value $answer @('runtime_running')) -ne $true) {
        Stop-Walk 'the upgrade of a running installation did not go on with a running Runtime'
    }
    Assert-Installed 'this'
    Assert-Running
    Stop-Installed
    Assert-ConfigUnchanged $config
}

function Invoke-InterruptedWalk {
    New-InstalledRoot 'previous'
    # Two starts: an installation in use. Its first start records no seeded state yet, and the start
    # after the undo below is judged as one of a root that ran before.
    Start-Installed
    Stop-Installed
    Start-Installed
    $release = $script:Builds['this'].Dir
    $null = Invoke-Lab $script:Lab @('release', 'stage', $release, '--facts', (Join-Path $release 'release-facts.json'))
    $kept = Join-Path $script:Root "install\builds\$SourceSha\tools\actinglab.exe"

    # Of a one way upgrade too: no Runtime of this build started in it, so no edge is asked.
    $operation = Stop-DeployHalfway $kept
    $null = Invoke-Lab $kept @('undo', $operation)
    Assert-Installed 'previous'
    Assert-Stopped
    Start-Installed

    $operation = Stop-DeployHalfway $kept
    $answer = Invoke-Lab $kept @('op', 'resume', $operation)
    Assert-PostCheck $answer 'op resume'
    Assert-Installed 'this'
    Assert-Running
    # `deploy` hands its hold back once the Runtime is alive; a resumed one names how.
    $handback = Get-Value $answer @('next', 'release_hold')
    if ($null -ne $handback) {
        $null = Invoke-Lab $script:Lab ([string[]]$handback)
    }
    Stop-Installed
}

# What a red run leaves to read: nobody can look at the runner afterwards. The configuration, which
# holds the salt, is never printed.
function Write-Report {
    if ($null -ne $script:LastAnswer) {
        foreach ($file in @($script:LastAnswer, "$($script:LastAnswer).err.log")) {
            if (Test-Path -LiteralPath $file -PathType Leaf) {
                $text = [IO.File]::ReadAllText($file)
                Write-Host "---- $([IO.Path]::GetFileName($file)), $($text.Length) characters"
                Write-Host $text.Substring(0, [Math]::Min($text.Length, 20000))
            }
        }
    }
    $operations = Join-Path $script:Root 'install\operations'
    if (Test-Path -LiteralPath $operations) {
        foreach ($file in @(Get-ChildItem -LiteralPath $operations -Filter 'op-*.json' | Sort-Object Name -Descending | Select-Object -First 3)) {
            $journal = Read-Json $file.FullName
            Write-Host "---- $($journal['operation_id']) $($journal['kind']), result $(Get-Value $journal @('result', 'code'))"
            foreach ($step in @($journal['steps'])) {
                Write-Host "  $($step['n']) $($step['kind']) $($step['target']) $($step['state'])"
            }
        }
    }
    $logs = Join-Path $script:Root 'watchdog'
    if (Test-Path -LiteralPath $logs) {
        foreach ($file in @(Get-ChildItem -LiteralPath $logs -Filter 'actingd-*.log' | Sort-Object Name -Descending | Select-Object -First 2)) {
            Write-Host "---- last 40 lines of $($file.Name)"
            Get-Content -LiteralPath $file.FullName -Tail 40 | Write-Host
        }
    }
}

try {
    if ($SourceSha -cnotmatch '\A[0-9a-f]{40}\z') {
        Stop-Walk "-SourceSha is not 40 lowercase hexadecimal digits: $SourceSha"
    }
    if (Test-Path -LiteralPath $script:Root) {
        Stop-Walk "$($script:Root) exists already"
    }
    New-Item -ItemType Directory -Path $script:Answers -Force | Out-Null
    $drive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($WorkRoot))
    $memory = (Get-CimInstance -ClassName Win32_OperatingSystem).FreePhysicalMemory
    Write-Host "install walk ${Walk}: $([Math]::Round($drive.AvailableFreeSpace / 1GB, 1)) GiB free on $($drive.Name), $([Math]::Round($memory / 1MB, 1)) GiB of memory free"

    Read-Release 'this' (New-ReleaseDir)
    if ($script:Builds['this'].Commit -cne $SourceSha) {
        Stop-Walk "the packages are of $($script:Builds['this'].Commit), not of $SourceSha"
    }
    if ($Walk -cne 'new') {
        if (-not $PreviousReleaseDir) {
            Stop-Walk 'it needs -PreviousReleaseDir'
        }
        Read-Release 'previous' ([IO.Path]::GetFullPath($PreviousReleaseDir))
    }
    switch -CaseSensitive ($Walk) {
        'new' { Invoke-NewWalk }
        'upgrade' { Invoke-UpgradeWalk }
        'interrupted' { Invoke-InterruptedWalk }
        default { Stop-Walk 'no such walk' }
    }
    Write-Host "install walk ${Walk}: passed, $($script:Calls) commands"
}
catch {
    try {
        Write-Report
    }
    catch {
        Write-Host "install walk: the report of the failure failed too: $($_.Exception.Message)"
    }
    throw
}
finally {
    # Nothing the walk started outlives it: whatever runs from its own folder.
    foreach ($process in @(Get-CimInstance -ClassName Win32_Process |
                Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith("$WorkRoot\", [StringComparison]::OrdinalIgnoreCase) })) {
        Write-Host "install walk: stopping $($process.Name) pid $($process.ProcessId)"
        Stop-Process -Id $process.ProcessId -Force -ErrorAction Continue
    }
}
