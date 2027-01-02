# SPDX-License-Identifier: AGPL-3.0-only

<#
Workflow #441 (since 0.12.205): writes THIRD-PARTY-NOTICES.txt of one release package, the Runtime's
or the Tools': for each of its programs every crates.io package it is built from, the other
third-party parts it carries, and the text of each license.

It reads the output of `cargo tree` the Windows build gives it, the package sources cargo fetched
for the build, the standard license texts in distribution/windows/license-texts, and the declaration
distribution/windows/third-party-notices.json. It downloads nothing and starts no program.

A package whose source holds no license text fails the run, unless the declaration names it in
`packages_without_text` with its version, the license it declares, the standard text that stands for
it, and in `copyright` the copyright line upstream states, word for word, or null when upstream
states none; `copyright_source` says where that was read. A version the entry does not name fails: its
line has to be read again. The standard texts are kept without their template's own copyright line, and
one that still holds it fails. Every problem is named before the run fails, not only the first.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $Package,

    # Files with the output of `cargo tree --prefix depth --format '{p}|{l}'`, one per cargo run that
    # built programs; a program's packages are read from the one tree its package is a root of.
    [Parameter(Mandatory)][string[]] $TreePath,

    # <CARGO_HOME>\registry\src.
    [Parameter(Mandatory)][string] $CrateSourceRoot,

    # The line `rustc --version` prints.
    [Parameter(Mandatory)][string] $RustVersion,

    [Parameter(Mandatory)][string] $OutputPath,

    [string] $RepositoryRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..')),

    # One <SPDX id>.txt per license.
    [string] $StandardTextRoot = (Join-Path $RepositoryRoot 'distribution/windows/license-texts'),

    [string] $DeclarationPath = (Join-Path $RepositoryRoot 'distribution/windows/third-party-notices.json'),

    [string] $ToolSourcesPath = (Join-Path $RepositoryRoot 'scripts/windows-tools/windows-tool-sources.v1.json')
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# The names of a package's files that are printed, and among them those that can hold the license
# itself; a shorter file only points at a text.
$noticeFilePattern = '^(licen[cs]e|copying|unlicen[cs]e|copyright|notice|patents)'
$licenseFilePattern = '^(licen[cs]e|copying|unlicen[cs]e)'
$fullTextBytes = 500

$problems = [Collections.Generic.List[string]]::new()
$texts = [Collections.Generic.List[string]]::new()
$textNumbers = [Collections.Generic.Dictionary[string, int]]::new([StringComparer]::Ordinal)

function Read-Tree {
    param([Parameter(Mandatory)][string] $Path)

    $roots = [Collections.Generic.Dictionary[string, string]]::new([StringComparer]::Ordinal)
    $packages = [Collections.Generic.Dictionary[string, object]]::new([StringComparer]::Ordinal)
    $edges = [Collections.Generic.Dictionary[string, object]]::new([StringComparer]::Ordinal)
    # The package printed last at each depth, from the root down to the line before.
    $above = [Collections.Generic.List[string]]::new()
    foreach ($line in [IO.File]::ReadAllLines($Path)) {
        # A package whose dependencies were printed before ends in ' (*)'; ' (proc-macro)' marks a
        # procedural macro.
        $text = $line.TrimEnd()
        if ($text.EndsWith(' (*)', [StringComparison]::Ordinal)) {
            $text = $text.Substring(0, $text.Length - 4)
        }
        $text = $text.Replace(' (proc-macro)', '')
        if ($text.Length -eq 0) {
            continue
        }
        $match = [regex]::Match($text, '\A(?<depth>[0-9]+) ?(?<name>[A-Za-z_][A-Za-z0-9_-]*) v(?<version>[0-9A-Za-z.+-]+)(?<source>[^|]*)\|(?<license>.*)\z')
        if (-not $match.Success) {
            throw "third_party_notices_failed: cargo tree printed a line this script does not read: $text"
        }
        $depth = [int]$match.Groups['depth'].Value
        $name = $match.Groups['name'].Value
        $version = $match.Groups['version'].Value
        $source = $match.Groups['source'].Value
        $license = $match.Groups['license'].Value.Trim()
        # Only a package of the default registry prints no source; a path is a workspace crate.
        $inWorkspace = $source -cmatch '\A \((?:[A-Za-z]:\\|/)'
        if ($source.Length -ne 0 -and -not $inWorkspace) {
            throw "third_party_notices_failed: $name $version is not a crates.io package (source$source)"
        }
        if (-not $inWorkspace -and $license.Length -eq 0) {
            throw "third_party_notices_failed: $name $version declares no license expression"
        }
        if ($depth -gt $above.Count) {
            throw "third_party_notices_failed: cargo tree skips a depth at: $text"
        }
        $key = "$name $version"
        if (-not $packages.ContainsKey($key)) {
            $packages.Add($key, [pscustomobject]@{
                Name = $name
                Version = $version
                License = $license
                InWorkspace = $inWorkspace
            })
            $edges.Add($key, [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal))
        }
        elseif ($packages[$key].License -cne $license) {
            throw "third_party_notices_failed: cargo tree prints $key with two licenses"
        }
        if ($depth -eq 0) {
            $roots[$name] = $key
        }
        else {
            [void]$edges[$above[$depth - 1]].Add($key)
        }
        $above.RemoveRange($depth, $above.Count - $depth)
        $above.Add($key)
    }
    return [pscustomobject]@{ Roots = $roots; Packages = $packages; Edges = $edges }
}

# The packages reached from $Root, itself among them, in ordinal order.
function Get-Closure {
    param(
        [Parameter(Mandatory)] $Tree,
        [Parameter(Mandatory)][string] $Root
    )

    $reached = [Collections.Generic.SortedSet[string]]::new([StringComparer]::Ordinal)
    $waiting = [Collections.Generic.Queue[string]]::new()
    $waiting.Enqueue($Root)
    while ($waiting.Count -gt 0) {
        $key = $waiting.Dequeue()
        if ($reached.Add($key)) {
            foreach ($next in $Tree.Edges[$key]) {
                $waiting.Enqueue($next)
            }
        }
    }
    return @($reached)
}

# The number of the text $Path holds; a text that differs from an earlier one only in its spacing
# keeps the earlier one's number.
function Add-Text {
    param([Parameter(Mandatory)][string] $Path)

    $bytes = [IO.File]::ReadAllBytes($Path)
    try {
        $text = [Text.UTF8Encoding]::new($false, $true).GetString($bytes)
    }
    catch [Text.DecoderFallbackException] {
        # A file that is not UTF-8 is read as Windows-1252, whose quotation marks Latin-1 lacks.
        $text = [Text.CodePagesEncodingProvider]::Instance.GetEncoding(1252).GetString($bytes)
    }
    $text = $text.TrimStart([char]0xFEFF).Replace("`r`n", "`n").Replace("`r", "`n")
    $text = [regex]::Replace($text, '[ \t\f]+(?=\n|\z)', '').Trim([char]10)
    $key = [regex]::Replace($text, '\s+', ' ').Trim()
    if ($key.Length -eq 0) {
        throw "third_party_notices_failed: $Path holds no text"
    }
    if (-not $textNumbers.ContainsKey($key)) {
        $texts.Add($text)
        $textNumbers.Add($key, $texts.Count)
    }
    return $textNumbers[$key]
}

function Get-CrateFolder {
    param([Parameter(Mandatory)][string] $Leaf)

    foreach ($registry in @(Get-ChildItem -LiteralPath $CrateSourceRoot -Directory)) {
        $folder = Join-Path $registry.FullName $Leaf
        if (Test-Path -LiteralPath $folder -PathType Container) {
            return $folder
        }
    }
    return $null
}

# Whom a package's manifest names as its authors, without their addresses, and its repository, or its
# home page when it names no repository.
function Get-ManifestCredit {
    param([Parameter(Mandatory)][string] $Folder)

    $manifest = [IO.File]::ReadAllText((Join-Path $Folder 'Cargo.toml'))
    $authors = [regex]::Match($manifest, '(?ms)^authors = \[(?<list>.*?)\]')
    $names = @(
        foreach ($author in [regex]::Matches($authors.Groups['list'].Value, '"([^"]*)"')) {
            [regex]::Replace($author.Groups[1].Value, '\s*<[^>]*>', '').Trim()
        }
    )
    $credit = if ($names.Count -eq 0) { 'its manifest names no author' } else { "its manifest names $($names -join ', ')" }
    foreach ($field in @('repository', 'homepage')) {
        $address = [regex]::Match($manifest, "(?m)^$field = ""([^""]*)""")
        if ($address.Success) {
            $credit += ", $($address.Groups[1].Value)"
            break
        }
    }
    return $credit
}

$declaration = Get-Content -LiteralPath $DeclarationPath -Raw | ConvertFrom-Json -Depth 20 -AsHashtable
if ([string]$declaration['schema_version'] -cne 'actingcommand.third-party-notices.v1') {
    throw "third_party_notices_failed: the declaration's schema_version is '$($declaration['schema_version'])'"
}
$definition = $declaration['packages'][$Package]
if ($null -eq $definition) {
    throw "third_party_notices_failed: the declaration has no package '$Package'"
}
$standardTextsSource = [string]$declaration['standard_texts_source']
if ($standardTextsSource.Length -eq 0) {
    throw 'third_party_notices_failed: the declaration does not say where the standard texts come from'
}
foreach ($file in @(Get-ChildItem -LiteralPath $StandardTextRoot -File)) {
    $template = [regex]::Match([IO.File]::ReadAllText($file.FullName), '(?im)^.*<(year|owner|copyright holders?)>.*$')
    if ($template.Success) {
        $problems.Add("standard text $($file.Name): it holds its template's own copyright line: $($template.Value.Trim())")
    }
}
$toolSources = Get-Content -LiteralPath $ToolSourcesPath -Raw | ConvertFrom-Json -Depth 100 -AsHashtable
$trees = @(foreach ($path in $TreePath) { Read-Tree -Path $path })

# 1. Each program and the packages it is built from.
$programs = @(
    foreach ($program in $definition['programs']) {
        $crate = [string]$program['package']
        $rooted = @($trees | Where-Object { $_.Roots.ContainsKey($crate) })
        if ($rooted.Count -ne 1) {
            throw "third_party_notices_failed: $($program['file']): $crate is a root of $($rooted.Count) dependency trees, not of one"
        }
        [pscustomobject]@{
            File = [string]$program['file']
            Tree = $rooted[0]
            Reached = @(Get-Closure -Tree $rooted[0] -Root $rooted[0].Roots[$crate])
        }
    }
)
if ($programs.Count -eq 0) {
    throw "third_party_notices_failed: the declaration names no program of the package '$Package'"
}
$used = [Collections.Generic.SortedDictionary[string, object]]::new([StringComparer]::Ordinal)
foreach ($program in $programs) {
    foreach ($key in $program.Reached) {
        if (-not $used.ContainsKey($key)) {
            $used.Add($key, [pscustomobject]@{
                Crate = $program.Tree.Packages[$key]
                Programs = [Collections.Generic.List[string]]::new()
            })
        }
        $used[$key].Programs.Add($program.File)
    }
}

# 2. The other third-party parts. Each one declared must come with a program of this package.
$componentLines = [Collections.Generic.List[string]]::new()
foreach ($component in $declaration['components']) {
    $name = [string]$component['name']
    $builtFrom = $component['built_from']
    $bringers = @()
    if ($null -eq $builtFrom) {
        $carriers = @($programs | ForEach-Object { $_.File })
    }
    else {
        $bringers = @($used.Values | Where-Object { $_.Crate.Name -ceq $builtFrom })
        $carriers = @($bringers | ForEach-Object { $_.Programs } | Sort-Object -Unique)
    }
    if ($carriers.Count -eq 0) {
        $problems.Add("component ${name}: no program of the package is built from $builtFrom")
        continue
    }
    $version = $null
    if ($component['rust_version']) {
        $version = $RustVersion
    }
    elseif ($component['tool_source']) {
        $pin = $toolSources['components'][[string]$component['tool_source']]
        if ($null -eq $pin) {
            $problems.Add("component ${name}: windows-tool-sources.v1.json has no $($component['tool_source'])")
            continue
        }
        if ([string]$pin['license']['id'] -cne [string]$component['license']) {
            $problems.Add("component ${name}: the declaration says $($component['license']), windows-tool-sources.v1.json $($pin['license']['id'])")
            continue
        }
        $version = [string]$pin['version']
    }
    elseif ($bringers.Count -ne 0 -and -not $bringers[0].Crate.InWorkspace) {
        $version = "as bundled by $($bringers[0].Crate.Name) $($bringers[0].Crate.Version)"
    }
    $numbers = @(
        foreach ($text in $component['texts']) {
            $path = if ($text.ContainsKey('standard')) {
                Join-Path $StandardTextRoot "$($text['standard']).txt"
            }
            elseif ($text.ContainsKey('repository')) {
                Join-Path $RepositoryRoot $text['repository']
            }
            else {
                $crateFolder = Get-CrateFolder -Leaf "$($bringers[0].Crate.Name)-$($bringers[0].Crate.Version)"
                if ($null -ne $crateFolder) { Join-Path $crateFolder $text['crate_file'] }
            }
            if (-not $path -or -not (Test-Path -LiteralPath $path -PathType Leaf)) {
                $problems.Add("component ${name}: its license text is missing: $($text.Values -join ', ')")
                continue
            }
            "[$(Add-Text -Path $path)]"
        }
    )
    if ($numbers.Count -eq 0) {
        $problems.Add("component ${name}: the declaration gives no license text that could be read")
        continue
    }
    $componentLines.Add("Component: $name")
    if ($version) {
        $componentLines.Add("    Version: $version")
    }
    $componentLines.Add("    License: $($component['license'])")
    foreach ($copyright in $component['copyright']) {
        $componentLines.Add("    Copyright: $copyright")
    }
    $componentLines.Add("    Source: $($component['source'])")
    $componentLines.Add("    In: $($carriers -join ', ')")
    $componentLines.Add("    $($component['note'])")
    $componentLines.Add("    Texts: $($numbers -join ' ')")
    $componentLines.Add('')
}

# 3. Every crates.io package with the texts it publishes.
$withoutText = @{}
foreach ($entry in $declaration['packages_without_text']) {
    $withoutText[[string]$entry['name']] = $entry
    $name = [string]$entry['name']
    if (@($trees | ForEach-Object { $_.Packages.Values } | Where-Object { $_.Name -ceq $name }).Count -eq 0) {
        Write-Host "::warning title=Third-party notices::packages_without_text names $name, which no program is built from any more"
    }
}
$packageLines = [Collections.Generic.List[string]]::new()
$standing = [Collections.Generic.List[string]]::new()
$packageCount = 0
foreach ($key in $used.Keys) {
    $crate = $used[$key].Crate
    if ($crate.InWorkspace) {
        continue
    }
    $packageCount++
    $folder = Get-CrateFolder -Leaf "$($crate.Name)-$($crate.Version)"
    if ($null -eq $folder) {
        $problems.Add("${key}: its source is not below the crate source folder")
        continue
    }
    $files = @(Get-ChildItem -LiteralPath $folder -File |
        Where-Object { $_.Name -match $noticeFilePattern } | Sort-Object -Property Name)
    $full = @($files | Where-Object { $_.Name -match $licenseFilePattern -and $_.Length -ge $fullTextBytes })
    $references = @(foreach ($file in $files) { "[$(Add-Text -Path $file.FullName)] $($file.Name)" })
    $credits = @()
    $entry = $withoutText[$crate.Name]
    if ($full.Count -eq 0) {
        if ($null -eq $entry) {
            $problems.Add("$key ($($crate.License)): its source holds no license text and packages_without_text does not name it")
            continue
        }
        if ([string]$entry['license'] -cne $crate.License) {
            $problems.Add("${key}: packages_without_text says $($entry['license']), the package declares $($crate.License)")
            continue
        }
        if ([string]$entry['version'] -cne $crate.Version) {
            $problems.Add("${key}: packages_without_text was read at version '$($entry['version'])'; read upstream's copyright line again at $($crate.Version)")
            continue
        }
        # A null says upstream states no copyright line; an absent member says nobody looked.
        if (-not $entry.ContainsKey('copyright') -or -not $entry['copyright_source']) {
            $problems.Add("${key}: packages_without_text does not say which copyright line upstream states, or null for none, and where that was read")
            continue
        }
        $standardPath = Join-Path $StandardTextRoot "$($entry['text']).txt"
        if (-not (Test-Path -LiteralPath $standardPath -PathType Leaf)) {
            $problems.Add("${key}: there is no standard text of $($entry['text'])")
            continue
        }
        $references += "[$(Add-Text -Path $standardPath)] the standard text of $($entry['text'])"
        $credits = @(
            if ($crate.License -cne [string]$entry['text']) {
                "Used here under: $($entry['text'])"
            }
            if ($entry['copyright']) {
                "Copyright: $($entry['copyright'])"
                "    from $($entry['copyright_source'])."
            }
            else {
                'Copyright: upstream states no copyright line.'
                "    $($entry['copyright_source'])."
            }
            "The published package holds no license text; $(Get-ManifestCredit -Folder $folder)."
        )
        $standing.Add("$key ($($entry['text']))")
    }
    elseif ($null -ne $entry) {
        Write-Host "::warning title=Third-party notices::packages_without_text names $($crate.Name), but $key holds its license text, which is used"
    }
    $packageLines.Add("Package: $key")
    $packageLines.Add("    License: $($crate.License)")
    $packageLines.Add("    In: $($used[$key].Programs -join ', ')")
    foreach ($credit in $credits) {
        $packageLines.Add("    $credit")
    }
    $packageLines.Add("    Texts: $($references -join ', ')")
    $packageLines.Add('')
}

if ($problems.Count -ne 0) {
    throw "third_party_notices_failed: $($problems.Count) problem(s) in the $Package package:`n$($problems -join "`n")"
}

# 4. The file.
$rule = '=' * 78
$out = [Collections.Generic.List[string]]::new()
$out.Add("THIRD-PARTY NOTICES OF ACTINGCOMMAND RUNTIME, $(([string]$definition['title']).ToUpperInvariant()) PACKAGE")
$out.Add('')
$out.Add('ActingCommand Runtime itself is licensed under AGPL-3.0-only; the file LICENSE beside this one is')
$out.Add('its text. Its source is')
$out.Add([string]$declaration['source'])
$out.Add('at the commit that commit_sha in BUILD-MANIFEST.json names.')
$out.Add('')
$out.Add('The Windows build writes this file from Cargo.lock and the sources it built. It names, for each')
$out.Add('program of this package, the crates.io packages the program is built from (normal and build')
$out.Add('dependencies, x86_64-pc-windows-msvc), then the other third-party parts, then every package with')
$out.Add('its license, then the license texts. A number in brackets is the number of a text in the last')
$out.Add('part; a text that several packages share is printed once.')
$out.Add('')
$out.Add('Where a package publishes no license text, and where a part is given a standard one, the text is')
$out.Add('that of the SPDX license list,')
$out.Add($standardTextsSource)
$out.Add('without the line its template keeps for a copyright. The copyright line upstream states, or that')
$out.Add('it states none, stands at the package or part. The bracketed fields in the appendix of the Apache')
$out.Add('License are part of that license.')
foreach ($note in $definition['notes']) {
    $out.Add('')
    $out.Add([string]$note)
}
$out.Add('')
$out.Add($rule)
$out.Add('PROGRAMS')
$out.Add($rule)
$out.Add('')
foreach ($program in $programs) {
    $crates = @($program.Reached | Where-Object { -not $program.Tree.Packages[$_].InWorkspace })
    $out.Add("Program: $($program.File)")
    $out.Add("    Built from $($crates.Count) crates.io packages:")
    foreach ($crate in $crates) {
        $out.Add("    $crate")
    }
    $out.Add('')
}
$out.Add($rule)
$out.Add('OTHER THIRD-PARTY PARTS')
$out.Add($rule)
$out.Add('')
$out.AddRange($componentLines)
$out.Add($rule)
$out.Add('CRATES.IO PACKAGES')
$out.Add($rule)
$out.Add('')
$out.AddRange($packageLines)
$out.Add($rule)
$out.Add('LICENSE TEXTS')
$out.Add($rule)
for ($index = 0; $index -lt $texts.Count; $index++) {
    $out.Add('')
    $out.Add("-------- Text [$($index + 1)] --------")
    $out.Add('')
    $out.Add($texts[$index])
}
$outputFull = [IO.Path]::GetFullPath($OutputPath)
New-Item -ItemType Directory -Path (Split-Path -Parent $outputFull) -Force | Out-Null
[IO.File]::WriteAllText($outputFull, (($out -join "`n") + "`n"), [Text.UTF8Encoding]::new($false))

Write-Host "third-party notices of the $Package package: $($programs.Count) programs, $packageCount crates.io packages, $($texts.Count) license texts, $((Get-Item -LiteralPath $outputFull).Length) bytes"
Write-Host "packages that publish no license text, given the standard one: $(if ($standing.Count) { $standing -join '; ' } else { 'none' })"
