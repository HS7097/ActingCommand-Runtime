# SPDX-License-Identifier: AGPL-3.0-only

<#
Workflow #441 (since 0.12.205): NOTICE.md states where the images of the documentation come from, in
the line `Origin: ...` of its section "Images and fonts of the documentation". While that line is
missing or still says that it is to be added, a release candidate (vX.Y.Z-rc.N) and every release from
v1.0.0 on fail. Any other build gives a warning: a pull request's, and a v0.Y.Z release, published as
a pre-release or not.
#>
[CmdletBinding()]
param(
    # vX.Y.Z or vX.Y.Z-rc.N; empty in a build that is no release.
    [string] $ReleaseTag = '',

    [string] $NoticePath = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../../NOTICE.md'))
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$required = $ReleaseTag.Contains('-') -or ($ReleaseTag.Length -ne 0 -and $ReleaseTag -cnotmatch '\Av0\.')

$notice = [IO.File]::ReadAllText($NoticePath).Replace("`r`n", "`n")
$section = [regex]::Match($notice, '(?ms)^## Images and fonts of the documentation\n(?<body>.*?)(?=^## |\z)')
$origin = [regex]::Match($section.Groups['body'].Value, '(?m)^Origin:[ ]*(?<text>\S.*)$')
# \u5F85\u8865 is the Chinese for "to be added".
if ($origin.Success -and $origin.Groups['text'].Value -notmatch '\Ato be added|\u5F85\u8865') {
    Write-Host "image origin: $($origin.Groups['text'].Value)"
    return
}
$missing = 'NOTICE.md does not state yet where the program icon and the diagrams of the documentation come from'
if ($required) {
    throw "image_origin_missing: $missing; a release candidate and a release from v1.0.0 on need it ($ReleaseTag)"
}
Write-Host "::warning title=Image origin::$missing"
