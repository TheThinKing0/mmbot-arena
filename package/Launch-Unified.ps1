#requires -Version 5.1
<#
.PARAMETER CrashReport
If the launcher stops unexpectedly, save a local report with the kit version and exit status.
#>
[CmdletBinding()]
param(
    [switch]$CheckOnly,
    [switch]$NoGameLog,
    [switch]$GameLog,
    [string]$MegaMekHome,
    [string]$GameData,
    [string]$JavaHome,
    [string]$JavaLibraries,
    [string]$PrivateHome,
    [string]$CrashReport
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$bundle = (Resolve-Path -LiteralPath $PSScriptRoot).Path
$manifestPath = Join-Path $bundle 'manifest.json'
if (!(Test-Path -LiteralPath $manifestPath -PathType Leaf)) {
    throw "Missing manifest.json in $bundle."
}
$manifest = Get-Content -LiteralPath $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json

function Verify-File([string]$Path, [string]$Pin, [string]$Description) {
    if (!(Test-Path -LiteralPath $Path -PathType Leaf) -or (Get-Item -LiteralPath $Path).Length -eq 0) {
        throw "Missing or empty $Description ($Path)."
    }
    $hash = [Security.Cryptography.SHA256]::Create()
    $stream = [IO.File]::OpenRead($Path)
    try {
        $actual = [BitConverter]::ToString($hash.ComputeHash($stream)).Replace('-', '').ToLowerInvariant()
    } finally {
        $stream.Dispose()
        $hash.Dispose()
    }
    if ($actual -cne $Pin) {
        throw "Integrity check failed for $Description ($Path)."
    }
}

function Quote-Arg([string]$Value) {
    if ($Value.Contains('"')) { throw "Path contains unsupported quote character: $Value" }
    '"' + ($Value -replace '(\\+)$', '$1$1') + '"'
}

function Is-Java21([string]$Folder) {
    if (!$Folder -or !(Test-Path -LiteralPath (Join-Path $Folder 'bin/java.exe') -PathType Leaf) -or
        !(Test-Path -LiteralPath (Join-Path $Folder 'release') -PathType Leaf)) {
        return $false
    }
    $rel = Get-Content -LiteralPath (Join-Path $Folder 'release') -Raw
    return ($rel -match '(?m)^JAVA_VERSION="21[."]') -and ($rel -match '(?m)^OS_ARCH="(?:amd64|x86_64)"')
}

function Find-SystemJava21 {
    if ($env:JAVA_HOME -and (Is-Java21 $env:JAVA_HOME)) { return $env:JAVA_HOME }
    foreach ($root in @('C:\Program Files\Eclipse Adoptium', 'C:\Program Files\Java', 'C:\Program Files\Microsoft')) {
        if (Test-Path -LiteralPath $root -PathType Container) {
            $match = Get-ChildItem -LiteralPath $root -Directory -Filter '*21*' |
                Where-Object { Is-Java21 $_.FullName } |
                Select-Object -First 1
            if ($match) { return $match.FullName }
        }
    }
    return $null
}

if (!$MegaMekHome) {
    $runtimeCandidate = Join-Path $bundle 'Runtime'
    $MegaMekHome = if (Test-Path -LiteralPath $runtimeCandidate -PathType Container) { $runtimeCandidate } else { $bundle }
}
if (!$GameData)      { $GameData      = Join-Path $MegaMekHome 'data' }
if (!$JavaHome -and $manifest.PSObject.Properties['java_exe']) {
    $saved = [string]$manifest.java_exe
    if ($saved -and (Test-Path -LiteralPath $saved -PathType Leaf)) {
        $candidate = Split-Path -Parent (Split-Path -Parent $saved)
        if (Is-Java21 $candidate) { $JavaHome = $candidate }
    }
}
if (!$JavaHome)      { $JavaHome      = Find-SystemJava21 }
if (!$JavaLibraries) { $JavaLibraries = Join-Path $bundle 'lib' }
if (!$PrivateHome)   { $PrivateHome   = Join-Path $MegaMekHome 'home' }

if (!(Is-Java21 $JavaHome)) {
    throw 'Java 21 x64 was not found. Install Temurin 21 x64 or pass -JavaHome <path>.'
}
foreach ($folder in @($MegaMekHome, $JavaLibraries)) {
    if (!(Test-Path -LiteralPath $folder -PathType Container)) {
        throw "Missing required folder: $folder"
    }
}
if (!(Test-Path -LiteralPath $PrivateHome -PathType Container)) {
    [void][IO.Directory]::CreateDirectory($PrivateHome)
}

$jarName = if ($manifest.jar) { [string]$manifest.jar } else { 'MMBot-Arena-Bots.jar' }
$jarPath = Join-Path $bundle $jarName
Verify-File $jarPath ([string]$manifest.jar_sha256) $jarName

$botsDir = Join-Path $bundle 'bots'
foreach ($prop in $manifest.bots.PSObject.Properties) {
    Verify-File (Join-Path $bundle $prop.Name) ([string]$prop.Value) "bot executable $($prop.Name)"
}

$libJars = @()
foreach ($dep in $manifest.dependencies) {
    $name = [string]$dep.name
    $depPath = Join-Path $JavaLibraries $name
    Verify-File $depPath ([string]$dep.sha256) "runtime library $name"
    $libJars += $depPath
}

$homeData = Join-Path $MegaMekHome 'data'
if (!(Test-Path -LiteralPath $homeData -PathType Container)) {
    throw "Missing game data folder: $homeData. Run the installer again."
}
$factionsDir = Join-Path $homeData 'universe/factions'
if (!(Test-Path -LiteralPath $factionsDir -PathType Container) -or
    !(Get-ChildItem -LiteralPath $factionsDir -File -Recurse | Select-Object -First 1)) {
    throw "Missing or empty faction data at $factionsDir. Ensure game data is unpacked under $homeData."
}

foreach ($item in @('mmconf/skins/defaultSkin.xml', 'mmconf/milestoneReleases.yml')) {
    $p = Join-Path $MegaMekHome $item
    if (!(Test-Path -LiteralPath $p -PathType Leaf)) { throw "Missing configuration asset: $p" }
}
foreach ($item in @('images/hexes/defaulthexset.txt', 'images/hexes/atmospheric.tileset', 'universe/eras.xml', 'sounds/call.wav')) {
    $p = Join-Path $GameData $item
    if (!(Test-Path -LiteralPath $p -PathType Leaf)) { throw "Missing game data asset: $p" }
}
if (!(Test-Path -LiteralPath (Join-Path $GameData 'boards') -PathType Container)) {
    throw "Missing boards directory under $GameData"
}
if (!(Get-ChildItem -LiteralPath (Join-Path $GameData 'mekfiles/meks') -File -Filter '*.mtf' -Recurse | Select-Object -First 1)) {
    throw "Missing unpacked .mtf files under $GameData\mekfiles\meks"
}

$javaExe = Join-Path $JavaHome 'bin/java.exe'

$modProc = [Diagnostics.Process]::new()
try {
    $modProc.StartInfo.FileName = $javaExe
    $modProc.StartInfo.Arguments = '--list-modules'
    $modProc.StartInfo.UseShellExecute = $false
    $modProc.StartInfo.CreateNoWindow = $true
    $modProc.StartInfo.RedirectStandardOutput = $true
    $modProc.StartInfo.RedirectStandardError = $true
    foreach ($v in @('JAVA_TOOL_OPTIONS','_JAVA_OPTIONS','JDK_JAVA_OPTIONS','CLASSPATH')) {
        $modProc.StartInfo.EnvironmentVariables.Remove($v)
    }
    if (!$modProc.Start()) { throw 'Could not start java.exe --list-modules.' }
    $mods = $modProc.StandardOutput.ReadToEndAsync()
    $null = $modProc.StandardError.ReadToEndAsync()
    if (!$modProc.WaitForExit(60000)) {
        $modProc.Kill()
        throw 'Timed out checking Java modules.'
    }
    if ($modProc.ExitCode -ne 0 -or $mods.Result -notmatch '(?m)^java\.desktop@21\b' -or $mods.Result -notmatch '(?m)^java\.xml@21\b') {
        throw 'Java 21 desktop/xml modules unavailable.'
    }
} finally { $modProc.Dispose() }

$cp = (@($jarPath) + $libJars) -join ';'
$gameLogEnabled = !$NoGameLog.IsPresent
$jvmArgs = @(
    '-Xmx4096m',
    '--add-opens', 'java.base/java.util=ALL-UNNAMED',
    '--add-opens', 'java.base/java.util.concurrent=ALL-UNNAMED',
    '-Dsun.awt.disablegrab=true',
    '-XX:-UseBASE64Intrinsics',
    '-Dsentry.enabled=false',
    '-Dsentry.dsn=',
    "-Duser.home=$PrivateHome",
    "-Dmegamek.bots.dir=$botsDir",
    "-Dmegamek.data.dir=$GameData"
)
if ($gameLogEnabled) {
    $jvmArgs += '-Dmegamek.gamelog.enabled=true'
}
$jvmArgs += @('-cp', $cp, 'megamek.client.bot.princess.UnifiedLobbyMain')
if ($CheckOnly) {
    $jvmArgs += '--check-only'
}

$proc = [Diagnostics.Process]::new()
try {
    $proc.StartInfo.FileName = $javaExe
    $proc.StartInfo.Arguments = ($jvmArgs | ForEach-Object { Quote-Arg $_ }) -join ' '
    $proc.StartInfo.WorkingDirectory = $MegaMekHome
    # Without this folder MegaMek skips the first round's automatic save.
    New-Item -ItemType Directory -Force -Path (Join-Path $MegaMekHome 'savegames') | Out-Null
    $proc.StartInfo.UseShellExecute = $false
    if ($CheckOnly) {
        $proc.StartInfo.CreateNoWindow = $true
        $proc.StartInfo.RedirectStandardOutput = $true
        $proc.StartInfo.RedirectStandardError = $true
    }
    # Java and bot settings in the environment must not change the game.
    foreach ($name in @('JAVA_TOOL_OPTIONS','_JAVA_OPTIONS','JDK_JAVA_OPTIONS','CLASSPATH','SENTRY_DSN')) {
        $proc.StartInfo.EnvironmentVariables.Remove($name)
    }
    foreach ($name in @($proc.StartInfo.EnvironmentVariables.Keys)) {
        if ($name -cmatch '^BOT_') {
            $proc.StartInfo.EnvironmentVariables.Remove($name)
        }
    }
    if (!$proc.Start()) { throw 'Failed to start MMBot Arena.' }
    if ($CheckOnly) {
        $out = $proc.StandardOutput.ReadToEndAsync()
        $err = $proc.StandardError.ReadToEndAsync()
        if (!$proc.WaitForExit(120000)) {
            $proc.Kill()
            throw 'Timed out during -CheckOnly launch validation.'
        }
        if ($proc.ExitCode -ne 0) {
            throw "CheckOnly failed (exit $($proc.ExitCode)): $($err.Result)"
        }
        $outText = $out.Result
        if ($outText -notmatch '(?m)^DATA-READY\t') {
            throw "CheckOnly did not report ready data directory: $outText $($err.Result)"
        }
        Write-Output "CHECKONLY-OK version=$($manifest.version) jar=$($manifest.jar_sha256) bots=$(@($manifest.bots.PSObject.Properties).Count) libs=$($libJars.Count) gamelog=$gameLogEnabled"
        exit 0
    }
    $proc.WaitForExit()
    if ($proc.ExitCode -ne 0 -and $CrashReport) {
        try {
            $report = [IO.File]::Open($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($CrashReport),
                [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
            try {
                $bytes = [Text.Encoding]::UTF8.GetBytes("version=$($manifest.version)`nexitCode=$($proc.ExitCode)`n")
                $report.Write($bytes, 0, $bytes.Length)
            } finally { $report.Dispose() }
        } catch {
            Write-Error -ErrorAction Continue $_
        }
    }
    exit $proc.ExitCode
} finally {
    $proc.Dispose()
}
