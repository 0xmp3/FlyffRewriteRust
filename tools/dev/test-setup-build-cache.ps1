<#
.SYNOPSIS
  Tests tools\dev\setup-build-cache.ps1 against hand-kept config files, in a temp folder (the real configs are
  never touched). Every case checks the script's verdict and exit code, and afterwards that each file is either
  byte-for-byte untouched or parsed by cargo. Exit code 0 = all cases passed.
  Run: powershell -ExecutionPolicy Bypass -File tools\dev\test-setup-build-cache.ps1
#>
$ErrorActionPreference = 'Stop'
$script = Join-Path $PSScriptRoot 'setup-build-cache.ps1'
$failed = 0

function Test-CargoParses([string]$Path) {
    $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ('cfgcheck-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Force -Path (Join-Path $tmp 'src'), (Join-Path $tmp '.cargo') | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $tmp 'Cargo.toml'), "[package]`nname = `"cfgcheck`"`nversion = `"0.0.0`"`nedition = `"2021`"`n")
    [System.IO.File]::WriteAllText((Join-Path $tmp 'src\lib.rs'), '')
    Copy-Item -LiteralPath $Path -Destination (Join-Path $tmp '.cargo\config.toml')
    Push-Location $tmp
    try { cmd /c 'cargo metadata --no-deps --offline --format-version 1 >nul 2>&1' } finally { Pop-Location }
    $ok = ($LASTEXITCODE -eq 0)
    Remove-Item -Recurse -Force -LiteralPath $tmp
    return $ok
}

# $Cargo / $Sccache / $Worktrees: the files' content before the run ($null = no file). $Expect: regexes that must each match
# some output line. $After: what the worktrees' file must hold afterwards. $Exit: the expected exit code. $Untouched: files that must keep their bytes.
function Test-Case($Name, $Cargo, $Sccache, [string[]]$Expect, [int]$Exit, [string[]]$Untouched = @(), [switch]$DryRun, $Worktrees = $null, $After = $null) {
    $t = Join-Path ([System.IO.Path]::GetTempPath()) ('setup-test-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
    $files = @{ cargo = "$t\cargo\config.toml"; sccache = "$t\sccache\config"; worktrees = "$t\worktrees\.cargo\config.toml" }
    foreach ($k in 'cargo', 'sccache', 'worktrees') {
        $content = switch ($k) { 'cargo' { $Cargo } 'sccache' { $Sccache } 'worktrees' { $Worktrees } }
        if ($null -ne $content) {
            New-Item -ItemType Directory -Force -Path (Split-Path -Parent $files[$k]) | Out-Null
            [System.IO.File]::WriteAllText($files[$k], $content)
        }
    }
    $before = @{}
    foreach ($k in $files.Keys) { if (Test-Path $files[$k]) { $before[$k] = [System.IO.File]::ReadAllBytes($files[$k]) } }
    $argList = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $script, '-CargoConfig', $files.cargo, '-SccacheConfig', $files.sccache, '-WorktreesDir', "$t\worktrees")
    if ($DryRun) { $argList += '-DryRun' }
    $out = & powershell @argList
    $code = $LASTEXITCODE
    $why = @()
    if ($code -ne $Exit) { $why += "exit $code, expected $Exit" }
    foreach ($e in $Expect) { if (-not ($out | Where-Object { $_ -match $e })) { $why += "no line matches /$e/" } }
    foreach ($k in $Untouched) {
        $now = if (Test-Path $files[$k]) { [System.IO.File]::ReadAllBytes($files[$k]) } else { $null }
        if (($null -eq $before[$k]) -ne ($null -eq $now) -or ($now -and (Compare-Object $before[$k] $now))) { $why += "$k changed" }
    }
    foreach ($k in $files.Keys) {
        if ($Untouched -contains $k -or -not (Test-Path $files[$k])) { continue }
        $bytes = [System.IO.File]::ReadAllBytes($files[$k])
        if ($bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF) { $why += "$k has a BOM" }
        if (-not (Test-CargoParses $files[$k])) { $why += "cargo refuses $k" }
    }
    if ($null -ne $After -and [System.IO.File]::ReadAllText($files.worktrees) -cne $After) { $why += 'the worktrees file is not what it should be' }
    if ($DryRun -and $null -eq $Worktrees -and (Get-ChildItem $t -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.FullName -eq $files.worktrees })) { $why += 'dry run wrote a file' }
    Remove-Item -Recurse -Force -LiteralPath $t -ErrorAction SilentlyContinue
    if ($why) {
        $script:failed++
        Write-Output "FAIL  $Name"
        $why | ForEach-Object { Write-Output "        $_" }
        $out | ForEach-Object { Write-Output "        | $_" }
    } else {
        Write-Output "ok    $Name"
    }
}

$W = 'rustc-wrapper = "sccache"'
Test-Case 'C1 nothing there, dry run: writes nothing' $null $null @('would create.*rustc-wrapper', 'ok .*incremental.*not set') 0 -DryRun
Test-Case 'C2 nothing there: creates both' $null $null @('created.*rustc-wrapper', 'created.*cache\.disk', 'ok .*incremental.*not set') 0
Test-Case 'C3 all set already: ok' "[build]`n$W`n" "[cache.disk]`nsize = 42949672960`n" @('ok .*rustc-wrapper', 'ok .*cache\.disk') 0 @('cargo', 'sccache')
Test-Case 'C4 different value: left alone' "[build]`n$W`n" "[cache.disk]`nsize = 1073741824`n" @('DIFFERENT.*cache\.disk') 1 @('sccache')
Test-Case 'C5 [build] without the key: manual' "[build]`njobs = 4`n" $null @('MANUAL.*has \[build\] but not rustc-wrapper') 1 @('cargo')
Test-Case 'C6 header with a comment (review): ok' "[build] # cache`n$W`n" $null @('ok .*rustc-wrapper') 0 @('cargo')
Test-Case 'C7 header with a comment, no key: manual' "[build] # cache`njobs = 4`n" $null @('MANUAL.*rustc-wrapper') 1 @('cargo')
Test-Case 'C8 dotted key (review): manual, not appended' "build.$W`n" $null @('MANUAL.*rustc-wrapper.*form') 1 @('cargo')
Test-Case 'C9 inline table: manual' "build = { jobs = 4 }`n" $null @('MANUAL.*rustc-wrapper.*form') 1 @('cargo')
Test-Case 'C10 spaces in the header: ok' "[ build ]`n$W`n" $null @('ok .*rustc-wrapper') 0 @('cargo')
Test-Case 'C11 [cache] with disk.size: manual' "[build]`n$W`n" "[cache]`ndisk.size = 1073741824`n" @('MANUAL.*cache\.disk.*form') 1 @('sccache')
Test-Case 'C12 child table [build.x] only: manual' "[build.x]`ny = 1`n" $null @('MANUAL.*rustc-wrapper.*form') 1 @('cargo')
Test-Case 'C13 unrelated broken file: refused, not written' "[alias]`nx = `n" $null @('REFUSED.*rustc-wrapper') 1 @('cargo')
Test-Case 'C14 no table, no final newline: appended' "[alias]`nx = `"run`"" $null @('added.*rustc-wrapper') 0
Test-Case 'C15 CRLF file with the setting: ok' "[build]`r`n$W`r`n" $null @('ok .*rustc-wrapper') 0 @('cargo')
Test-Case 'C16 trailing comment after the value: ok' "[build]`n$W  # cache`n" $null @('ok .*rustc-wrapper') 0 @('cargo')
# the worktrees' file: an old `incremental` goes, the rest stays (#200)
$ok = "[build]`n$W`n"
Test-Case 'C17 old value false: taken out, the rest stays' $ok $null @('removed .*incremental = false') 0 @('cargo') -Worktrees "# why`n[build]`nincremental = false`njobs = 4`n" -After "# why`n[build]`njobs = 4`n"
Test-Case 'C18 value true: taken out too, the table may end up empty' $ok $null @('removed .*incremental = true') 0 @('cargo') -Worktrees "[build]`r`nincremental = true  # x`r`n" -After "[build]`r`n"
Test-Case 'C19 not set, only in a comment: untouched' $ok $null @('ok .*incremental.*not set') 0 @('cargo', 'worktrees') -Worktrees "# incremental = false`n[build]`njobs = 4`n"
Test-Case 'C20 dotted key: manual' $ok $null @('MANUAL.*incremental') 1 @('cargo', 'worktrees') -Worktrees "build.incremental = false`n"
Test-Case 'C21 another table has one: manual, that one is not ours' $ok $null @('MANUAL.*incremental') 1 @('cargo', 'worktrees') -Worktrees "[build]`njobs = 4`n[profile.x]`nincremental = false`n"
Test-Case 'C22 dry run: says it, writes nothing' $ok "[cache.disk]`nsize = 42949672960`n" @('would remove.*incremental = false') 0 @('cargo', 'worktrees') -Worktrees "[build]`nincremental = false`n" -DryRun

if ($failed) { Write-Output "$failed case(s) failed"; exit 1 }
Write-Output 'all cases passed'
