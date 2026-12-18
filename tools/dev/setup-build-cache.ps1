<#
.SYNOPSIS
  Sets up the local build cache for parallel worktree sessions (#17): sccache as the rustc wrapper, sccache's
  cache size, and non-incremental builds for every worktree under <parent of the checkout>\worktrees.
  Details and measurements: tools\dev\README.md.

.DESCRIPTION
  Writes three settings, each only if it is missing. A setting that is already there with the same value is
  reported as ok; one with a different value is reported and left alone (exit code 1), never overwritten.
  Installs nothing: without sccache on PATH it says how to install it and stops.

.PARAMETER DryRun
  Shows what it would write, writes nothing.
.PARAMETER CacheSizeGiB
  sccache's disk cache limit (default 40).
.PARAMETER CargoConfig / SccacheConfig / WorktreesDir
  Override the three locations (defaults: ~/.cargo/config.toml, %APPDATA%\Mozilla\sccache\config\config,
  <parent of this checkout>\worktrees). Used by the self-test; normally left out.
#>
param(
    [switch]$DryRun,
    [int]$CacheSizeGiB = 40,
    [string]$CargoConfig = (Join-Path $HOME '.cargo\config.toml'),
    [string]$SccacheConfig = (Join-Path $env:APPDATA 'Mozilla\sccache\config\config'),
    [string]$WorktreesDir = ''
)

$ErrorActionPreference = 'Stop'

if (-not $WorktreesDir) {
    # next to the MAIN checkout, also when this runs from a slot: git's common dir is the main checkout's .git
    $common = git -C $PSScriptRoot rev-parse --path-format=absolute --git-common-dir
    if ($LASTEXITCODE -ne 0 -or -not $common) { throw 'not inside a git checkout: pass -WorktreesDir' }
    $WorktreesDir = Join-Path (Split-Path -Parent (Split-Path -Parent $common)) 'worktrees'
}
$script:problems = 0

# UTF-8 without BOM: PowerShell 5.1's Set-Content -Encoding utf8 writes a BOM, which TOML parsers may refuse.
function Write-Utf8NoBom([string]$Path, [string]$Text) {
    $dir = Split-Path -Parent $Path
    if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
    [System.IO.File]::WriteAllText($Path, $Text, (New-Object System.Text.UTF8Encoding $false))
}

# One `key = value` in one [table] of a TOML file. Adds the table when the file has none; never edits an
# existing table (a merge by regex could break the file): that case is reported for a manual edit.
function Set-TomlSetting([string]$Path, [string]$Table, [string]$Key, [string]$Value, [string]$Comment) {
    $label = "$Path [$Table] $Key"
    $block = "`n# $Comment`n[$Table]`n$Key = $Value`n"
    if (-not (Test-Path $Path)) {
        if ($DryRun) { Write-Output "would create  $label = $Value"; return }
        Write-Utf8NoBom $Path $block.TrimStart()
        Write-Output "created       $label = $Value"
        return
    }
    $text = [System.IO.File]::ReadAllText($Path)
    $tablePattern = '(?m)^\s*\[' + [regex]::Escape($Table) + '\]\s*$'
    $m = [regex]::Match($text, $tablePattern)
    if (-not $m.Success) {
        if ($DryRun) { Write-Output "would add     $label = $Value"; return }
        $sep = if ($text.EndsWith("`n")) { '' } else { "`n" }
        Write-Utf8NoBom $Path ($text + $sep + $block)
        Write-Output "added         $label = $Value"
        return
    }
    # the table's body: up to the next [table] header or the end
    $rest = $text.Substring($m.Index + $m.Length)
    $next = [regex]::Match($rest, '(?m)^\s*\[')
    $body = if ($next.Success) { $rest.Substring(0, $next.Index) } else { $rest }
    $kv = [regex]::Match($body, '(?m)^\s*' + [regex]::Escape($Key) + '\s*=\s*([^#\r\n]*?)\s*(#.*)?$')
    if ($kv.Success -and $kv.Groups[1].Value -eq $Value) {
        Write-Output "ok            $label = $Value"
    } elseif ($kv.Success) {
        Write-Output "DIFFERENT     $label = $($kv.Groups[1].Value) (wanted $Value): left as it is, change it by hand"
        $script:problems++
    } else {
        Write-Output "MANUAL        ${label}: the file has [$Table] but not $Key; add '$Key = $Value' under it"
        $script:problems++
    }
}

if (-not (Get-Command sccache -ErrorAction SilentlyContinue)) {
    Write-Output 'sccache is not on PATH. Install it first (a download from crates.io, ~6 min):'
    Write-Output '    cargo install sccache --locked'
    exit 1
}

Set-TomlSetting $CargoConfig 'build' 'rustc-wrapper' '"sccache"' 'sccache: one compiler cache for every checkout and worktree (FlyffRewriteRust tools/dev/README.md)'
Set-TomlSetting $SccacheConfig 'cache.disk' 'size' ([string]([int64]$CacheSizeGiB * 1GB)) "sccache's disk cache limit: $CacheSizeGiB GiB"
Set-TomlSetting (Join-Path $WorktreesDir '.cargo\config.toml') 'build' 'incremental' 'false' 'worktree slots build non-incremental, so sccache can cache them (FlyffRewriteRust tools/dev/README.md)'

if ($script:problems -gt 0) { exit 1 }
if (-not $DryRun) {
    Write-Output 'Next: sccache --stop-server (it restarts with the new config on the next build), then sccache --show-stats.'
}
