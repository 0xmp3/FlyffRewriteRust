<#
.SYNOPSIS
  Sets up the local build cache for parallel worktree sessions (#17): sccache as the rustc wrapper, sccache's
  cache size, and incremental builds for every worktree under <parent of the main checkout>\worktrees (#200; until
  2026-12-24 it was non-incremental).
  Details and measurements: tools\dev\README.md. Tests: tools\dev\test-setup-build-cache.ps1.

.DESCRIPTION
  Writes three settings, each only if it is missing. A setting that is already there with the same value is
  reported as ok; one with a different value is reported and left alone (exit code 1), never overwritten.
  The table is only added to a file that has it in NO form (a header, a dotted key, an inline table, a parent or
  child table): any other spelling is reported for a manual edit (exit code 1). Before replacing a file, cargo
  parses the new text in a throwaway project; a file cargo would refuse is never written. A broken user-level
  ~/.cargo/config.toml would stop every cargo command on the PC.
  Installs nothing: without sccache on PATH it says how to install it and stops.

.PARAMETER DryRun
  Shows what it would write, writes nothing.
.PARAMETER CacheSizeGiB
  sccache's disk cache limit (default 40).
.PARAMETER CargoConfig / SccacheConfig / WorktreesDir
  Override the three locations (defaults: ~/.cargo/config.toml, %APPDATA%\Mozilla\sccache\config\config,
  <parent of the main checkout>\worktrees). Used by the tests; normally left out.
#>
param(
    [switch]$DryRun,
    [int]$CacheSizeGiB = 40,
    [string]$CargoConfig = (Join-Path $HOME '.cargo\config.toml'),
    [string]$SccacheConfig = (Join-Path $env:APPDATA 'Mozilla\sccache\config\config'),
    [string]$WorktreesDir = ''
)

$ErrorActionPreference = 'Stop'
$script:problems = 0

if (-not $WorktreesDir) {
    # next to the MAIN checkout, also when this runs from a slot: git's common dir is the main checkout's .git
    $common = git -C $PSScriptRoot rev-parse --path-format=absolute --git-common-dir
    if ($LASTEXITCODE -ne 0 -or -not $common) { throw 'not inside a git checkout: pass -WorktreesDir' }
    $WorktreesDir = Join-Path (Split-Path -Parent (Split-Path -Parent $common)) 'worktrees'
}

# UTF-8 without BOM: PowerShell 5.1's Set-Content -Encoding utf8 writes a BOM, which TOML parsers may refuse.
function Write-Utf8NoBom([string]$Path, [string]$Text) {
    $dir = Split-Path -Parent $Path
    if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
    [System.IO.File]::WriteAllText($Path, $Text, (New-Object System.Text.UTF8Encoding $false))
}

# Does cargo accept $Text as a config file? Parsed as <tmp>\.cargo\config.toml next to a throwaway package
# (cargo reads config from the working directory up). Returns $null when it does, else cargo's error.
function Test-CargoParses([string]$Text) {
    $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ('cfgcheck-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
    try {
        Write-Utf8NoBom (Join-Path $tmp 'Cargo.toml') "[package]`nname = `"cfgcheck`"`nversion = `"0.0.0`"`nedition = `"2021`"`n"
        Write-Utf8NoBom (Join-Path $tmp 'src\lib.rs') ''
        Write-Utf8NoBom (Join-Path $tmp '.cargo\config.toml') $Text
        Push-Location $tmp
        try { $out = cmd /c 'cargo metadata --no-deps --offline --format-version 1 2>&1' } finally { Pop-Location }
        if ($LASTEXITCODE -eq 0) { return $null }
        return (($out | Where-Object { $_ -match 'error|could not|expected|duplicate|line' }) -join ' / ')
    } finally {
        Remove-Item -Recurse -Force -LiteralPath $tmp -ErrorAction SilentlyContinue
    }
}

# How $Table appears in $Text: 'none', 'header' (exactly one plain [table] header, possibly with spaces or a
# trailing comment; $Header = its match) or 'other' (a dotted key, an inline table, a parent or child table
# header, or several headers: any edit there needs a human).
function Get-TableForm([string]$Text, [string]$Table) {
    # @(...): a one-element pipeline result is a plain string, and $parts[0] would be its first character
    $parts = @($Table.Split('.') | ForEach-Object { [regex]::Escape($_) })
    $name = $parts -join '[ \t]*\.[ \t]*'
    $first = $parts[0]
    $exact = [regex]::Matches($Text, '(?m)^[ \t]*\[[ \t]*' + $name + '[ \t]*\][ \t]*(#.*)?\r?$')
    # every header that starts with the first part: [build], [build.x], [cache], [cache.disk], [ cache . disk ]
    $related = [regex]::Matches($Text, '(?m)^[ \t]*\[[ \t]*' + $first + '[ \t]*[\].]')
    # a key spelled from the first part, at any level: build.x = ..., build = { ... }, cache.disk.size = ...
    $keyed = [regex]::Matches($Text, '(?m)^[ \t]*' + $first + '[ \t]*[.=]')
    if ($exact.Count -eq 0 -and $related.Count -eq 0 -and $keyed.Count -eq 0) { return @{ Form = 'none' } }
    if ($exact.Count -eq 1 -and $related.Count -eq 1 -and $keyed.Count -eq 0) { return @{ Form = 'header'; Header = $exact[0] } }
    return @{ Form = 'other' }
}

# One `key = value` in one [table] of a TOML file.
function Set-TomlSetting([string]$Path, [string]$Table, [string]$Key, [string]$Value, [string]$Comment) {
    $label = "$Path [$Table] $Key"
    $block = "`n# $Comment`n[$Table]`n$Key = $Value`n"
    $text = if (Test-Path $Path) { [System.IO.File]::ReadAllText($Path) } else { $null }
    $verb = if ($null -eq $text) { 'create' } else { 'add' }
    if ($null -ne $text) {
        $form = Get-TableForm $text $Table
        if ($form.Form -eq 'other') {
            Write-Output "MANUAL        ${label}: [$Table] is spelled in a form this script does not edit (dotted key, inline table, a related table or several headers); add '$Key = $Value' to it by hand"
            $script:problems++
            return
        }
        if ($form.Form -eq 'header') {
            $h = $form.Header
            $rest = $text.Substring($h.Index + $h.Length)
            $next = [regex]::Match($rest, '(?m)^[ \t]*\[')
            $body = if ($next.Success) { $rest.Substring(0, $next.Index) } else { $rest }
            $kv = [regex]::Match($body, '(?m)^[ \t]*' + [regex]::Escape($Key) + '[ \t]*=[ \t]*([^#\r\n]*?)[ \t]*(#.*)?\r?$')
            if ($kv.Success -and $kv.Groups[1].Value -eq $Value) {
                Write-Output "ok            $label = $Value"
            } elseif ($kv.Success) {
                Write-Output "DIFFERENT     $label = $($kv.Groups[1].Value) (wanted $Value): left as it is, change it by hand"
                $script:problems++
            } else {
                Write-Output "MANUAL        ${label}: the file has [$Table] but not $Key; add '$Key = $Value' under it"
                $script:problems++
            }
            return
        }
    }
    # 'none' or no file: append the table (or create the file), but only text cargo can parse
    $new = if ($null -eq $text) { $block.TrimStart() } else { $text + $(if ($text.EndsWith("`n")) { '' } else { "`n" }) + $block }
    $err = Test-CargoParses $new
    if ($err) {
        Write-Output "REFUSED       ${label}: the result would not parse ($err); file left as it is"
        $script:problems++
        return
    }
    if ($DryRun) { Write-Output "$(('would ' + $verb).PadRight(13)) $label = $Value"; return }
    Write-Utf8NoBom $Path $new
    $done = if ($verb -eq 'create') { 'created' } else { 'added' }
    Write-Output "$($done.PadRight(13)) $label = $Value"
}

if (-not (Get-Command sccache -ErrorAction SilentlyContinue)) {
    Write-Output 'sccache is not on PATH. Install it first (a download from crates.io, ~6 min):'
    Write-Output '    cargo install sccache --locked'
    exit 1
}

Set-TomlSetting $CargoConfig 'build' 'rustc-wrapper' '"sccache"' 'sccache: one compiler cache for every checkout and worktree (FlyffRewriteRust tools/dev/README.md)'
Set-TomlSetting $SccacheConfig 'cache.disk' 'size' ([string]([int64]$CacheSizeGiB * 1GB)) "sccache's disk cache limit: $CacheSizeGiB GiB"
Set-TomlSetting (Join-Path $WorktreesDir '.cargo\config.toml') 'build' 'incremental' 'true' 'worktree slots build incrementally: a change builds in ~30 s, not 2.5 to 4 min (FlyffRewriteRust tools/dev/README.md)'

if ($script:problems -gt 0) { exit 1 }
if (-not $DryRun) {
    Write-Output 'Next: sccache --stop-server (it restarts with the new config on the next build), then sccache --show-stats.'
}
