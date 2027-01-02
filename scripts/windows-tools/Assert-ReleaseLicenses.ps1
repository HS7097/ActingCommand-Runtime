# SPDX-License-Identifier: AGPL-3.0-only

<#
Workflow #441 (since 0.12.205): one staged release package carries its license files. Its folder holds
LICENSE, the same bytes as this repository's, and THIRD-PARTY-NOTICES.txt; BUILD-MANIFEST.json lists
both; the notices name every program the manifest lists at the package's root, and no path of the
machine that built it. Anything else fails.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $ArtifactDirectory,

    [string] $LicensePath = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../../LICENSE')),

    # Folders of the building machine whose paths the notices may not hold.
    [AllowEmptyCollection()][string[]] $MachineRoot = @(
        @($env:GITHUB_WORKSPACE, $env:RUNNER_TEMP, $env:RUNNER_TOOL_CACHE, $env:USERPROFILE, $env:CARGO_HOME, $env:RUSTUP_HOME) |
            Where-Object { $_ }
    )
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$noticesName = 'THIRD-PARTY-NOTICES.txt'
$leaf = Split-Path -Leaf $ArtifactDirectory
$manifest = Get-Content -LiteralPath (Join-Path $ArtifactDirectory 'BUILD-MANIFEST.json') -Raw | ConvertFrom-Json -Depth 20
$listed = @($manifest.files | ForEach-Object { [string]$_.path })
foreach ($name in @('LICENSE', $noticesName)) {
    $path = Join-Path $ArtifactDirectory $name
    if (-not (Test-Path -LiteralPath $path -PathType Leaf) -or (Get-Item -LiteralPath $path).Length -eq 0) {
        throw "release_licenses_missing: $leaf holds no $name"
    }
    if ($listed -cnotcontains $name) {
        throw "release_licenses_missing: BUILD-MANIFEST.json of $leaf does not list $name"
    }
}
$shipped = (Get-FileHash -LiteralPath (Join-Path $ArtifactDirectory 'LICENSE') -Algorithm SHA256).Hash
if ($shipped -cne (Get-FileHash -LiteralPath $LicensePath -Algorithm SHA256).Hash) {
    throw "release_licenses_missing: the LICENSE of $leaf is not this repository's"
}

$notices = [IO.File]::ReadAllText([IO.Path]::GetFullPath((Join-Path $ArtifactDirectory $noticesName)))
$programs = @($listed | Where-Object { $_.EndsWith('.exe', [StringComparison]::OrdinalIgnoreCase) -and -not $_.Contains('/') })
if ($programs.Count -eq 0) {
    throw "release_licenses_missing: BUILD-MANIFEST.json of $leaf lists no program"
}
foreach ($program in $programs) {
    if (-not $notices.Contains("`nProgram: $program`n")) {
        throw "release_licenses_missing: the $noticesName of $leaf does not name $program"
    }
}
foreach ($root in $MachineRoot) {
    foreach ($form in @($root, $root.Replace('\', '/'))) {
        if ($notices.IndexOf($form, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
            throw "release_licenses_missing: the $noticesName of $leaf names a path of this machine"
        }
    }
}
Write-Host "release licenses: $leaf carries LICENSE and $noticesName, which names $($programs -join ', ')"
