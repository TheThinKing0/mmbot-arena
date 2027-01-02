<#
Make a MegaMek source tree with the Core Rulebook fixes applied.

  .\make-patched.ps1 -Clone DIR [-Ref REF] [-Commit] [-Build] [-Test]
  .\make-patched.ps1 MEGAMEK_DIR [-Commit] [-Build] [-Test]

  -Clone DIR    clone MegaMek into DIR\megamek (DIR is created and must not exist yet)
  -Ref REF      commit, tag or branch to check out after cloning (default: 48e12d6, the commit the fixes are
                cut against; "main" is MegaMek's current development line, which the nightly builds come from)
  MEGAMEK_DIR   use an existing MegaMek checkout instead (it must have no uncommitted changes)
  -Commit       commit each fix on its own (message: the fix's title); with -Clone, on a new branch core-rules
  -Build        compile with Gradle afterwards (gradlew :megamek:jar)
  -Test         run MegaMek's test suite afterwards, the fixes' own tests included (gradlew :megamek:test)
  -Through P    stop after bugs, core, new or buildings (includes preceding parts)
  -DataRef R    revision of mm-data to clone for Gradle (default: 611d880e2)

The fixes are applied in the order of fixes\series.txt with git apply. The script stops at the first fix that
does not apply and says which.
Gradle needs JDK 21 and an mm-data checkout beside the MegaMek one; with -Clone it is cloned when needed.
The same script for sh: make-patched.sh. If PowerShell refuses to run scripts:
  powershell -ExecutionPolicy Bypass -File make-patched.ps1 ...
#>
param(
    [Parameter(Position = 0)][string]$MegaMek = '',
    [string]$Clone = '',
    [string]$Ref = '48e12d63551581a5b5fb8b5047255dee969745a4',
    [string]$DataRef = '611d880e2cca14405c64be92f08261b85564150e',
    [ValidateSet('bugs','core','new','buildings','series')][string]$Through = 'series',
    [switch]$Commit,
    [switch]$Build,
    [switch]$Test,
    [switch]$Help
)

$PinShort = '48e12d6'
$MegaMekUrl = 'https://github.com/MegaMek/megamek.git'
$MmDataUrl = 'https://github.com/MegaMek/mm-data.git'
$Fixes = Join-Path $PSScriptRoot 'fixes'

function Stop-Script([string]$Why) {
    [Console]::Error.WriteLine("make-patched: $Why")
    exit 1
}

function Show-Usage([int]$Code) {
    $text = Get-Content -LiteralPath $PSCommandPath -TotalCount 22 | Select-Object -Skip 1
    $text | ForEach-Object { Write-Host $_ }
    exit $Code
}

function Test-Identity([string]$Tree) {
    & git -C $Tree var GIT_COMMITTER_IDENT *> $null
    if ($LASTEXITCODE -ne 0) { Stop-Script '-Commit needs a git identity (git config --global user.name and user.email)' }
}

if ($Help) { Show-Usage 0 }
if (-not $Clone -and -not $MegaMek) { Show-Usage 2 }
if ($Clone -and $MegaMek) { Stop-Script 'give either -Clone DIR or a MegaMek folder, not both' }
if (-not (Test-Path -LiteralPath (Join-Path $Fixes "$Through.txt"))) { Stop-Script 'no fixes\series.txt beside this script' }
if (-not (Get-Command git -ErrorAction SilentlyContinue)) { Stop-Script 'git is not installed' }

if ($Clone) {
    if (Test-Path -LiteralPath $Clone) { Stop-Script "$Clone already exists; give a new folder" }
    New-Item -ItemType Directory -Path $Clone | Out-Null
    $MegaMek = Join-Path $Clone 'megamek'
    Write-Host "Cloning MegaMek into $MegaMek ..."
    & git clone -q --filter=blob:none --no-checkout $MegaMekUrl $MegaMek
    if ($LASTEXITCODE -ne 0) { Stop-Script 'git clone failed' }
    if ($Commit) { Test-Identity $MegaMek }
    & git -C $MegaMek -c advice.detachedHead=false checkout -q $Ref
    if ($LASTEXITCODE -ne 0) { Stop-Script "cannot check out $Ref" }
    if ($Commit) {
        & git -C $MegaMek switch -q -c core-rules
        if ($LASTEXITCODE -ne 0) { Stop-Script 'cannot create branch core-rules' }
    }
}

if (-not (Test-Path -LiteralPath (Join-Path $MegaMek 'megamek\src'))) { Stop-Script "$MegaMek is not a MegaMek checkout (no megamek\src)" }
& git -C $MegaMek rev-parse --git-dir *> $null
if ($LASTEXITCODE -ne 0) { Stop-Script "$MegaMek is not a git checkout" }
$dirty = & git -C $MegaMek status --porcelain --untracked-files=no
if ($dirty) { Stop-Script "$MegaMek has uncommitted changes; start from a clean checkout" }
if ($Commit) { Test-Identity $MegaMek }
$at = (& git -C $MegaMek rev-parse --short=9 HEAD)
Write-Host "MegaMek at $at ($(& git -C $MegaMek log -1 --format=%cd --date=short))"

$applied = 0
foreach ($line in Get-Content -LiteralPath (Join-Path $Fixes "$Through.txt")) {
    $name = $line.Trim()
    if (-not $name -or $name.StartsWith('#')) { continue }
    $patch = Join-Path $Fixes $name
    if (-not (Test-Path -LiteralPath $patch)) { Stop-Script "fixes\series.txt names $name, which is not in fixes\" }
    $applyArgs = @('-C', $MegaMek, 'apply', '--whitespace=nowarn')
    if ($Commit) { $applyArgs += '--index' }   # with -Commit, git apply updates the index too
    $out = & git @applyArgs $patch 2>&1
    if ($LASTEXITCODE -ne 0) {
        $fix = $name -replace '\.patch$', ''
        [Console]::Error.WriteLine('')
        [Console]::Error.WriteLine("make-patched: fix $fix does not apply to MegaMek $at.")
        [Console]::Error.WriteLine("  The $applied fixes before it are applied; nothing of this one is.")
        foreach ($l in $out) { [Console]::Error.WriteLine("  git: $l") }
        [Console]::Error.WriteLine("  The fixes are cut against MegaMek $PinShort; -Clone DIR -Ref $PinShort gives a tree they apply to.")
        if (Test-Path -LiteralPath (Join-Path $PSScriptRoot 'tools\rebase_series.py')) {
            [Console]::Error.WriteLine('  tools\rebase_series.py reports which fixes conflict with a newer MegaMek and why.')
        }
        exit 1
    }
    if ($Commit) {
        $md = Join-Path $Fixes ($name -replace '\.patch$', '.md')
        $title = if (Test-Path -LiteralPath $md) { Get-Content -LiteralPath $md -TotalCount 1 -Encoding UTF8 } else { '' }
        if (-not $title) { $title = $name -replace '\.patch$', '' }
        & git -C $MegaMek -c maintenance.auto=false commit -q -m $title -m "Core Rulebook fix $($name.Split('-')[0])."
        if ($LASTEXITCODE -ne 0) { Stop-Script "commit of $name failed" }
    }
    $applied++
}
Write-Host "Applied $applied fixes."

if ($Build -or $Test) {
    $parent = Split-Path -Parent (Resolve-Path -LiteralPath $MegaMek).Path
    $data = Join-Path $parent 'mm-data'
    if (-not ((Test-Path (Join-Path $data 'build.gradle.kts')) -or (Test-Path (Join-Path $data 'build.gradle')))) {
        if (-not $Clone) { Stop-Script "Gradle needs mm-data beside the MegaMek folder: git clone $MmDataUrl `"$data`"" }
        Write-Host "Cloning mm-data ($DataRef) into $data ..."
        & git clone -q --filter=blob:none --no-checkout $MmDataUrl $data
        if ($LASTEXITCODE -ne 0) { Stop-Script 'mm-data clone failed' }
        & git -C $data -c advice.detachedHead=false checkout -q $DataRef
        if ($LASTEXITCODE -ne 0) { Stop-Script "cannot check out $DataRef" }
    }
    $tasks = @()
    if ($Build) { $tasks += ':megamek:jar' }
    if ($Test) { $tasks += ':megamek:test' }
    Write-Host "Running gradlew $($tasks -join ' ') ..."
    Push-Location -LiteralPath $MegaMek
    try { & .\gradlew.bat @tasks; $code = $LASTEXITCODE } finally { Pop-Location }
    if ($code -ne 0) { Stop-Script "Gradle failed (reports under $MegaMek\megamek\build\reports)" }
}

Write-Host "Done: $MegaMek"
Write-Host "To play: cd `"$MegaMek`"; .\gradlew.bat :megamek:run   (keep the game option Rules system at Core Rules)"
