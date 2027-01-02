# SPDX-License-Identifier: AGPL-3.0-only

<#
Workflow #441: Write-ThirdPartyNotices.ps1, Assert-ReleaseLicenses.ps1 and Assert-ImageOrigin.ps1
against made-up crates, a made-up declaration, a made-up package folder and a made-up NOTICE.md. No
cargo, no download, no program is started.
#>
[CmdletBinding()]
param(
    # A folder that does not exist yet; it is removed when every case passes.
    [Parameter(Mandatory)][string] $TestRoot
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$writer = Join-Path $PSScriptRoot 'Write-ThirdPartyNotices.ps1'
$checker = Join-Path $PSScriptRoot 'Assert-ReleaseLicenses.ps1'
$imageChecker = Join-Path $PSScriptRoot 'Assert-ImageOrigin.ps1'
$root = [IO.Path]::GetFullPath($TestRoot)
if (Test-Path -LiteralPath $root) {
    throw 'TestRoot must not already exist'
}

function Assert-True {
    param(
        [Parameter(Mandatory)][bool] $Condition,
        [Parameter(Mandatory)][string] $Message
    )
    if (-not $Condition) { throw $Message }
}

function Assert-Fails {
    param(
        [Parameter(Mandatory)][string] $Case,
        [Parameter(Mandatory)][string] $Expected,
        [Parameter(Mandatory)][scriptblock] $Action
    )
    $failure = $null
    try {
        & $Action
    }
    catch {
        $failure = $_.Exception.Message
    }
    if ($null -eq $failure) { throw "case '$Case' unexpectedly succeeded" }
    if (-not $failure.Contains($Expected)) { throw "case '$Case' failed for another reason: $failure" }
    Write-Host "PASS $Case"
}

function Write-Fixture {
    param(
        [Parameter(Mandatory)][string] $Path,
        [Parameter(Mandatory)][AllowEmptyString()][string] $Text
    )
    $full = Join-Path $root $Path
    New-Item -ItemType Directory -Path (Split-Path -Parent $full) -Force | Out-Null
    [IO.File]::WriteAllText($full, $Text, [Text.UTF8Encoding]::new($false))
}

# The made-up declaration; each failing case changes one thing in a fresh one.
function New-Declaration {
    return @{
        schema_version = 'actingcommand.third-party-notices.v1'
        source = 'https://example.invalid/source'
        standard_texts_source = 'https://example.invalid/standard-texts'
        packages = @{
            runtime = @{
                title = 'Runtime'
                notes = @()
                programs = @(@{ file = 'alpha.exe'; package = 'fixture-alpha' })
            }
            tools = @{
                title = 'Tools'
                notes = @('A note of the tools.')
                programs = @(
                    @{ file = 'beta.exe'; package = 'fixture-beta' },
                    @{ file = 'gamma.exe'; package = 'fixture-gamma' }
                )
            }
        }
        components = @(
            @{
                name = 'language library'; built_from = $null; rust_version = $true; license = 'MIT'
                copyright = @('The Language Developers'); source = 'https://example.invalid/language'
                note = 'In every program.'; texts = @(@{ standard = 'MIT' })
            },
            @{
                name = 'pinned tool'; built_from = 'fixture-shared'; tool_source = 'pinned-tool-1.2.3'; license = 'Apache-2.0'
                copyright = @('Copyright Pinned'); source = 'https://example.invalid/tool'
                note = 'Embedded.'; texts = @(@{ repository = 'texts/adapted.txt' })
            },
            @{
                name = 'bundled source'; built_from = 'crate-deep'; license = 'BSD-2-Clause'
                copyright = @('Copyright Bundled'); source = 'https://example.invalid/bundled'
                note = 'Compiled from source.'; texts = @(@{ crate_file = 'upstream/LICENSE' })
            }
        )
        packages_without_text = @(
            @{
                name = 'crate-bare'; version = '0.3.0+spec-1.0'; license = 'MIT'; text = 'MIT'
                copyright = 'Copyright (c) 2001 First Author'; copyright_source = 'LICENSE of https://example.invalid/bare'
            }
        )
    }
}

function Invoke-Writer {
    param(
        [Parameter(Mandatory)][string] $Package,
        [Parameter(Mandatory)][hashtable] $Declaration,
        [string[]] $Trees = @('workspace.tree.txt', 'bridge.tree.txt'),
        [string] $StandardTexts = 'standard'
    )
    Write-Fixture -Path 'declaration.json' -Text ($Declaration | ConvertTo-Json -Depth 10)
    $output = Join-Path $root "$Package/THIRD-PARTY-NOTICES.txt"
    & $writer -Package $Package `
        -TreePath @($Trees | ForEach-Object { Join-Path $root $_ }) `
        -CrateSourceRoot (Join-Path $root 'registry') `
        -StandardTextRoot (Join-Path $root $StandardTexts) `
        -RustVersion 'rustc 9.9.9 (fixture)' `
        -RepositoryRoot (Join-Path $root 'repository') `
        -DeclarationPath (Join-Path $root 'declaration.json') `
        -ToolSourcesPath (Join-Path $root 'sources.json') `
        -OutputPath $output
    return [IO.File]::ReadAllText($output)
}

# The lines below the line $Heading, up to the next empty line.
function Get-Entry {
    param(
        [Parameter(Mandatory)][string] $Notices,
        [Parameter(Mandatory)][string] $Heading
    )
    $match = [regex]::Match($Notices, "(?s)\n$([regex]::Escape($Heading))\n(?<body>.*?)\n\n")
    if (-not $match.Success) { throw "the notices have no entry '$Heading'" }
    return $match.Groups['body'].Value
}

# The program list: alpha and beta share a workspace crate, whose packages are printed once only, the
# second time as ' (*)'; gamma is the root of a cargo run of its own.
Write-Fixture -Path 'workspace.tree.txt' -Text (@(
    '0fixture-alpha v0.1.0 (C:\fixture\alpha)|AGPL-3.0-only'
    '1crate-macro v2.0.0 (proc-macro)|MIT OR Apache-2.0'
    '1fixture-shared v0.1.0 (C:\fixture\shared)|AGPL-3.0-only'
    '2crate-deep v1.0.0|MIT'
    ''
    '0fixture-beta v0.1.0 (C:\fixture\beta)|AGPL-3.0-only'
    '1fixture-shared v0.1.0 (C:\fixture\shared)|AGPL-3.0-only (*)'
    '1crate-bare v0.3.0+spec-1.0|MIT'
) -join "`n")
Write-Fixture -Path 'bridge.tree.txt' -Text (@(
    '0fixture-gamma v0.1.0 (C:\fixture\gamma)|AGPL-3.0-only'
    '1crate-deep v1.0.0|MIT'
) -join "`n")
Write-Fixture -Path 'foreign.tree.txt' -Text (@(
    '0fixture-gamma v0.1.0 (C:\fixture\gamma)|AGPL-3.0-only'
    '1crate-foreign v1.0.0 (https://example.invalid/foreign#0123abcd)|MIT'
) -join "`n")

$deepText = 'Deep license text. ' * 40
Write-Fixture -Path 'registry/index/crate-deep-1.0.0/LICENSE' -Text "$deepText`nIts end.`n"
Write-Fixture -Path 'registry/index/crate-deep-1.0.0/upstream/LICENSE' -Text ('Bundled license text. ' * 40)
# The same text with other line ends and spacing, beside a file that only points at a text.
Write-Fixture -Path 'registry/index/crate-macro-2.0.0/LICENSE-MIT' -Text "$deepText  `r`n  Its end.`r`n"
Write-Fixture -Path 'registry/index/crate-macro-2.0.0/COPYRIGHT' -Text 'See the license file.'
Write-Fixture -Path 'registry/index/crate-bare-0.3.0+spec-1.0/Cargo.toml' -Text "[package]`nname = `"crate-bare`"`nauthors = [`n    `"First Author <first@example.invalid>`",`n    `"Second Author`",`n]`nrepository = `"https://example.invalid/bare`"`n"
Write-Fixture -Path 'registry/index/crate-bare-0.3.0+spec-1.0/LICENSE' -Text 'MIT'
Write-Fixture -Path 'standard/MIT.txt' -Text ('Standard MIT text. ' * 40)
Write-Fixture -Path 'template/MIT.txt' -Text ("MIT License`n`nCopyright (c) <year> <copyright holders>`n`n" + ('Standard MIT text. ' * 40))
Write-Fixture -Path 'repository/texts/adapted.txt' -Text ('Adapted license text. ' * 40)
Write-Fixture -Path 'sources.json' -Text '{"components":{"pinned-tool-1.2.3":{"version":"1.2.3","license":{"id":"Apache-2.0"}}}}'

# 1. Each program names its own packages, those behind a ' (*)' line among them, and no other's.
$tools = Invoke-Writer -Package 'tools' -Declaration (New-Declaration)
$beta = Get-Entry -Notices $tools -Heading 'Program: beta.exe'
$gamma = Get-Entry -Notices $tools -Heading 'Program: gamma.exe'
Assert-True -Condition ($beta -ceq "    Built from 2 crates.io packages:`n    crate-bare 0.3.0+spec-1.0`n    crate-deep 1.0.0") -Message "beta.exe names other packages: $beta"
Assert-True -Condition ($gamma -ceq "    Built from 1 crates.io packages:`n    crate-deep 1.0.0") -Message "gamma.exe names other packages: $gamma"
Assert-True -Condition (-not $tools.Contains('crate-macro')) -Message 'the tools notices name a package no tool is built from'
Assert-True -Condition $tools.Contains("`nA note of the tools.`n") -Message 'the tools notices lack their note'
Assert-True -Condition $tools.Contains("`nhttps://example.invalid/source`n") -Message 'the notices do not say where the source is'
Write-Host 'PASS notices-program-packages'

# 2. A package that publishes no license text is given the standard one; its file is still named.
$bare = Get-Entry -Notices $tools -Heading 'Package: crate-bare 0.3.0+spec-1.0'
Assert-True -Condition ($bare.Contains('its manifest names First Author, Second Author, https://example.invalid/bare.') -and $bare.Contains('the standard text of MIT') -and $bare.Contains('] LICENSE,')) -Message "crate-bare is not credited: $bare"
Assert-True -Condition (-not $tools.Contains('first@example.invalid')) -Message 'the notices carry an address'
Assert-True -Condition $tools.Contains("`nhttps://example.invalid/standard-texts`n") -Message 'the notices do not say where the standard texts come from'
Write-Host 'PASS notices-standard-text'

# 2b. Beside it stands the copyright line upstream states with where it was read, or that there is none.
Assert-True -Condition $bare.Contains("    Copyright: Copyright (c) 2001 First Author`n        from LICENSE of https://example.invalid/bare.`n") -Message "crate-bare lacks its copyright line: $bare"
$declaration = New-Declaration
$declaration.packages_without_text[0].copyright = $null
$declaration.packages_without_text[0].copyright_source = 'https://example.invalid/bare holds no license file'
$unstated = Get-Entry -Notices (Invoke-Writer -Package 'tools' -Declaration $declaration) -Heading 'Package: crate-bare 0.3.0+spec-1.0'
Assert-True -Condition $unstated.Contains("    Copyright: upstream states no copyright line.`n        https://example.invalid/bare holds no license file.`n") -Message "crate-bare is given a copyright line: $unstated"
Write-Host 'PASS notices-copyright-line'

# 3. The other parts: their version, the programs that carry them, and their texts.
$pinned = Get-Entry -Notices $tools -Heading 'Component: pinned tool'
Assert-True -Condition ($pinned.Contains('Version: 1.2.3') -and $pinned.Contains("    In: beta.exe`n")) -Message "the pinned tool is not in beta.exe alone: $pinned"
Assert-True -Condition (Get-Entry -Notices $tools -Heading 'Component: bundled source').Contains('Version: as bundled by crate-deep 1.0.0') -Message 'the bundled source does not name its package'
$language = Get-Entry -Notices $tools -Heading 'Component: language library'
Assert-True -Condition ($language.Contains('Version: rustc 9.9.9 (fixture)') -and $language.Contains("    In: beta.exe, gamma.exe`n")) -Message "the language library is not in every program: $language"
foreach ($text in @('Bundled license text.', 'Adapted license text.', 'Standard MIT text.', 'Deep license text.')) {
    Assert-True -Condition $tools.Contains($text) -Message "the notices lack the text '$text'"
}
Write-Host 'PASS notices-components'

# 4. A text that differs in its spacing alone is printed once.
$runtime = Invoke-Writer -Package 'runtime' -Declaration (New-Declaration)
Assert-True -Condition ([regex]::Matches($runtime, '(?m)Its end\.$').Count -eq 1) -Message 'a shared license text is not printed exactly once'
Assert-True -Condition (Get-Entry -Notices $runtime -Heading 'Program: alpha.exe').Contains('Built from 2 crates.io packages') -Message 'alpha.exe names other packages'
Write-Host 'PASS notices-shared-text'

# 5. What is missing fails the run.
Assert-Fails -Case 'package-without-text' -Expected 'crate-bare 0.3.0+spec-1.0 (MIT): its source holds no license text' -Action {
    $declaration = New-Declaration
    $declaration.packages_without_text = @()
    Invoke-Writer -Package 'tools' -Declaration $declaration
}
Assert-Fails -Case 'package-with-another-license' -Expected 'packages_without_text says Zlib, the package declares MIT' -Action {
    $declaration = New-Declaration
    $declaration.packages_without_text[0].license = 'Zlib'
    Invoke-Writer -Package 'tools' -Declaration $declaration
}
Assert-Fails -Case 'package-read-at-another-version' -Expected "packages_without_text was read at version '0.2.0'" -Action {
    $declaration = New-Declaration
    $declaration.packages_without_text[0].version = '0.2.0'
    Invoke-Writer -Package 'tools' -Declaration $declaration
}
Assert-Fails -Case 'package-without-its-copyright-line' -Expected 'does not say which copyright line upstream states' -Action {
    $declaration = New-Declaration
    $declaration.packages_without_text[0].Remove('copyright')
    Invoke-Writer -Package 'tools' -Declaration $declaration
}
Assert-Fails -Case 'standard-text-with-the-template-line' -Expected "its template's own copyright line: Copyright (c) <year> <copyright holders>" -Action {
    Invoke-Writer -Package 'tools' -Declaration (New-Declaration) -StandardTexts 'template'
}
Assert-Fails -Case 'component-without-text'-Expected 'component pinned tool: its license text is missing: texts/none.txt' -Action {
    $declaration = New-Declaration
    $declaration.components[1].texts[0].repository = 'texts/none.txt'
    Invoke-Writer -Package 'tools' -Declaration $declaration
}
Assert-Fails -Case 'component-in-no-program' -Expected 'no program of the package is built from crate-absent' -Action {
    $declaration = New-Declaration
    $declaration.components[2].built_from = 'crate-absent'
    Invoke-Writer -Package 'tools' -Declaration $declaration
}
Assert-Fails -Case 'program-in-no-tree' -Expected 'gamma.exe: fixture-gamma is a root of 0 dependency trees' -Action {
    Invoke-Writer -Package 'tools' -Declaration (New-Declaration) -Trees @('workspace.tree.txt')
}
Assert-Fails -Case 'package-of-another-source' -Expected 'crate-foreign 1.0.0 is not a crates.io package' -Action {
    Invoke-Writer -Package 'tools' -Declaration (New-Declaration) -Trees @('workspace.tree.txt', 'foreign.tree.txt')
}

# 6. The check of a staged package.
function New-StagedPackage {
    param(
        [Parameter(Mandatory)][string] $Name,
        [string[]] $Listed = @('beta.exe', 'gamma.exe', 'folder/other.exe', 'LICENSE', 'THIRD-PARTY-NOTICES.txt'),
        [string] $License = 'The license.',
        [string] $Notices = $tools
    )
    Write-Fixture -Path "$Name/LICENSE" -Text $License
    Write-Fixture -Path "$Name/THIRD-PARTY-NOTICES.txt" -Text $Notices
    Write-Fixture -Path "$Name/BUILD-MANIFEST.json" -Text (@{ files = @($Listed | ForEach-Object { @{ path = $_ } }) } | ConvertTo-Json -Depth 4)
    return (Join-Path $root $Name)
}
Write-Fixture -Path 'LICENSE' -Text 'The license.'
$license = Join-Path $root 'LICENSE'
$machine = @('C:\build-machine\home')
& $checker -ArtifactDirectory (New-StagedPackage -Name 'staged') -LicensePath $license -MachineRoot $machine
Write-Host 'PASS staged-package'
Assert-Fails -Case 'staged-without-license' -Expected 'holds no LICENSE' -Action {
    & $checker -ArtifactDirectory (New-StagedPackage -Name 'staged-empty' -License '') -LicensePath $license -MachineRoot $machine
}
Assert-Fails -Case 'staged-with-another-license' -Expected "is not this repository's" -Action {
    & $checker -ArtifactDirectory (New-StagedPackage -Name 'staged-other' -License 'Another license.') -LicensePath $license -MachineRoot $machine
}
Assert-Fails -Case 'staged-notices-not-listed' -Expected 'does not list THIRD-PARTY-NOTICES.txt' -Action {
    & $checker -ArtifactDirectory (New-StagedPackage -Name 'staged-unlisted' -Listed @('beta.exe', 'LICENSE')) -LicensePath $license -MachineRoot $machine
}
Assert-Fails -Case 'staged-program-not-named' -Expected 'does not name delta.exe' -Action {
    & $checker -ArtifactDirectory (New-StagedPackage -Name 'staged-delta' -Listed @('delta.exe', 'LICENSE', 'THIRD-PARTY-NOTICES.txt')) -LicensePath $license -MachineRoot $machine
}
Assert-Fails -Case 'staged-with-a-machine-path' -Expected 'names a path of this machine' -Action {
    & $checker -ArtifactDirectory (New-StagedPackage -Name 'staged-path' -Notices "$tools`nC:/build-machine/home/file`n") -LicensePath $license -MachineRoot $machine
}

# 7. Where the images come from. A line of another section does not state it.
$imagesHeading = "# NOTICE.md`n`n## Images and fonts of the documentation`n`nThe images.`n`n"
$nextSection = "## Another section`n`nOrigin: elsewhere.`n"
Write-Fixture -Path 'images/open.md' -Text ($imagesHeading + "Origin: to be added. The owner states it.`n`n" + $nextSection)
Write-Fixture -Path 'images/absent.md' -Text ($imagesHeading + $nextSection)
Write-Fixture -Path 'images/stated.md' -Text ($imagesHeading + "Origin: drawn for this project.`n`n" + $nextSection)
foreach ($build in @(
        @{ Name = 'pre-release'; Tag = 'v0.12.205'; Prerelease = 'true' },
        @{ Name = 'release-candidate'; Tag = 'v0.13.0-rc.1'; Prerelease = 'false' },
        @{ Name = 'release-from-1.0.0'; Tag = 'v1.0.0'; Prerelease = 'false' }
    )) {
    foreach ($state in @('open', 'absent')) {
        Assert-Fails -Case "images-$state-$($build.Name)" -Expected 'image_origin_missing' -Action {
            & $imageChecker -ReleaseTag $build.Tag -Prerelease $build.Prerelease -NoticePath (Join-Path $root "images/$state.md")
        }
    }
    & $imageChecker -ReleaseTag $build.Tag -Prerelease $build.Prerelease -NoticePath (Join-Path $root 'images/stated.md')
    Write-Host "PASS images-stated-$($build.Name)"
}
foreach ($build in @(@{ Name = 'no-release'; Tag = ''; Prerelease = '' }, @{ Name = 'release-before-1.0.0'; Tag = 'v0.12.205'; Prerelease = 'false' })) {
    # The warning is caught here: it is made up, and GitHub would show it as the build's own.
    $said = @(& $imageChecker -ReleaseTag $build.Tag -Prerelease $build.Prerelease -NoticePath (Join-Path $root 'images/open.md') 6>&1 | ForEach-Object { "$_" }) -join "`n"
    Assert-True -Condition ($said.StartsWith('::warning title=Image origin::', [StringComparison]::Ordinal)) -Message "the open origin gives no warning in $($build.Name)"
    Write-Host "PASS images-open-$($build.Name)"
}

Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction Stop
Write-Host 'third-party notices tests passed'
