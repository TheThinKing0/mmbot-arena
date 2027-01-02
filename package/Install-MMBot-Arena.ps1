#requires -Version 5.1
<#
.SYNOPSIS
    Installs MMBot Arena 0.4, or with -CheckOnly checks that everything needed is present.
#>
[CmdletBinding()]
param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'MMBot Arena'),
    [string]$PackageDir = $PSScriptRoot,
    [string]$JavaHome,
    [string]$GameData,
    [string]$JavaLibraries,
    [switch]$DownloadGameData,
    [switch]$CheckOnly,
    [switch]$SkipShortcut
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
# Under -File, Windows PowerShell leaves $PSScriptRoot empty in parameter defaults.
if (!$PackageDir) { $PackageDir = $PSScriptRoot }

$ReleaseVersion = '0.4'
$RequiredBots = @('bots/queen.exe', 'bots/council.exe')

function Get-Sha256Hex([string]$Path) {
    $sha = [Security.Cryptography.SHA256]::Create()
    $fs = [IO.File]::OpenRead($Path)
    try {
        return [BitConverter]::ToString($sha.ComputeHash($fs)).Replace('-', '').ToLowerInvariant()
    } finally {
        $fs.Dispose()
        $sha.Dispose()
    }
}

function Assert-Sha256([string]$Path, [string]$Expected, [string]$Label) {
    if (!(Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "Missing ${Label}: $Path. Extract the complete 0.4 package again."
    }
    $actual = Get-Sha256Hex $Path
    if ($actual -cne $Expected.ToLowerInvariant()) {
        throw "Integrity check failed for $Label ($Path): expected $Expected, got $actual. Extract the complete 0.4 package again."
    }
}

function Test-Java21([string]$Folder) {
    if (!$Folder -or !(Test-Path -LiteralPath (Join-Path $Folder 'bin/java.exe') -PathType Leaf) -or
        !(Test-Path -LiteralPath (Join-Path $Folder 'release') -PathType Leaf)) {
        return $false
    }
    $release = Get-Content -LiteralPath (Join-Path $Folder 'release') -Raw
    return ($release -match '(?m)^JAVA_VERSION="21[."]') -and ($release -match '(?m)^OS_ARCH="(?:amd64|x86_64)"')
}

function Find-SystemJava21 {
    if ($env:JAVA_HOME -and (Test-Java21 $env:JAVA_HOME)) { return $env:JAVA_HOME }
    foreach ($root in @('C:\Program Files\Eclipse Adoptium', 'C:\Program Files\Java', 'C:\Program Files\Microsoft')) {
        if (Test-Path -LiteralPath $root -PathType Container) {
            $match = Get-ChildItem -LiteralPath $root -Directory -Filter '*21*' |
                Where-Object { Test-Java21 $_.FullName } |
                Select-Object -First 1
            if ($match) { return $match.FullName }
        }
    }
    return $null
}

$manifestPath = Join-Path $PackageDir 'manifest.json'
if (!(Test-Path -LiteralPath $manifestPath -PathType Leaf)) {
    throw "Missing manifest.json in $PackageDir. Run this installer from the extracted MMBot Arena 0.4 folder."
}
$manifest = Get-Content -LiteralPath $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
$data = $manifest.game_data
if ([string]$manifest.version -cne $ReleaseVersion) {
    throw "Unexpected package version '$([string]$manifest.version)' (expected '$ReleaseVersion'). Extract the complete 0.4 package again."
}

if (!$JavaHome) {
    $JavaHome = Find-SystemJava21
}
$dstData = Join-Path $InstallDir 'data'
$dataMark = Join-Path $InstallDir 'game-data-complete.txt'
function Test-Link([string]$Path) {
    (Test-Path -LiteralPath $Path) -and [bool]((Get-Item -LiteralPath $Path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)
}
function Assert-GameData([string]$Folder) {
    foreach ($asset in @('images/hexes/defaulthexset.txt', 'images/hexes/atmospheric.tileset', 'universe/eras.xml', 'sounds/call.wav')) {
        if (!(Test-Path -LiteralPath (Join-Path $Folder $asset) -PathType Leaf)) {
            throw "Not an unpacked MegaMek data folder: $Folder"
        }
    }
    $factions = Join-Path $Folder 'universe/factions'
    if (!(Test-Path -LiteralPath (Join-Path $Folder 'boards') -PathType Container) -or
        !(Test-Path -LiteralPath $factions -PathType Container) -or
        !(Get-ChildItem -LiteralPath $factions -File -Recurse | Select-Object -First 1)) {
        throw "Not an unpacked MegaMek data folder: $Folder"
    }
    if (!(Get-ChildItem -LiteralPath (Join-Path $Folder 'mekfiles/meks') -File -Filter '*.mtf' -Recurse | Select-Object -First 1)) {
        throw "Game data at $Folder does not contain unpacked .mtf files under mekfiles\meks."
    }
}
function Assert-GameDataRevision([string]$Folder) {
    foreach ($entry in $data.sha256.PSObject.Properties) {
        $path = Join-Path $Folder $entry.Name
        if ($entry.Name -match '\.(board|tileset|txt|mtf|xml)$' -and (Test-Path -LiteralPath $path -PathType Leaf)) {
            # Git for Windows can check out text with CRLF. Preserve other bytes, including the BOM.
            $bytes = [Text.Encoding]::GetEncoding(28591)
            $text = $bytes.GetString([IO.File]::ReadAllBytes($path)).Replace("`r`n", "`n")
            $sha = [Security.Cryptography.SHA256]::Create()
            try { $actual = [BitConverter]::ToString($sha.ComputeHash($bytes.GetBytes($text))).Replace('-', '').ToLowerInvariant() }
            finally { $sha.Dispose() }
            if ($actual -ceq [string]$entry.Value) { continue }
        }
        if (!(Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing game data file $($entry.Name): $path" }
        try { Assert-Sha256 $path ([string]$entry.Value) "game data file $($entry.Name)" }
        catch { throw "This game data does not match this version. ($($entry.Name))" }
    }
}
$dataMessage = 'Game data not found.'
$linkedData = Test-Link $dstData
$replaceData = $linkedData -or (Test-Path -LiteralPath $dstData)
$haveData = $false
if ($linkedData) {
    $dataMessage = "The game data folder is a link. This installer needs its own copy. The linked folder will stay unchanged."
} elseif ($replaceData) {
    if (!(Test-Path -LiteralPath $dstData -PathType Container)) {
        throw "A file is in the way at $dstData. Rename it or choose another -InstallDir."
    }
    $dataMessage = 'The installed game data is incomplete or has changed. This version needs a fresh copy.'
    if (Test-Path -LiteralPath $dataMark -PathType Leaf) {
        $origin = ([string](Get-Content -LiteralPath $dataMark -Raw)).Trim()
        if ($origin -match '^mm-data ([0-9a-f]{40})$' -and $Matches[1] -cne $data.commit) {
            $dataMessage = 'The installed game data belongs to an earlier version. This version needs newer game data.'
        } else {
            try {
                Assert-GameData $dstData
                Assert-GameDataRevision $dstData
                $haveData = $true
                $replaceData = $false
            } catch { Write-Verbose $_.Exception.Message }
        }
    }
}
if ($haveData -and !($GameData -and $CheckOnly)) {
    if ($GameData) { Write-Host "Keeping the game data that is already in $dstData." }
    $GameData = $dstData
}
if (!$replaceData -and !$GameData -and !$DownloadGameData) {
    foreach ($candidate in @((Join-Path $PackageDir 'Runtime\data'), (Join-Path $PackageDir 'data'))) {
        if (Test-Path -LiteralPath $candidate -PathType Container) {
            $GameData = $candidate
            break
        }
    }
}
if (!$JavaLibraries) {
    $libCandidate = Join-Path $PackageDir 'lib'
    if (Test-Path -LiteralPath $libCandidate -PathType Container) {
        $JavaLibraries = $libCandidate
    }
}

if (!(Test-Java21 $JavaHome)) {
    if ($JavaHome) { Write-Output "Not a 64-bit Java 21 folder: $JavaHome" }
    Write-Output @'
MMBot Arena needs 64-bit Java 21, which was not found. Install it with

  winget install EclipseAdoptium.Temurin.21.JRE

or from https://adoptium.net/temurin/releases/?version=21 and run this installer again.
If you have it in another folder, add -JavaHome "path".
'@
    exit 1
}

$jarName = if ($manifest.jar) { [string]$manifest.jar } else { 'MMBot-Arena-Bots.jar' }
$srcJar = Join-Path $PackageDir $jarName
Assert-Sha256 $srcJar ([string]$manifest.jar_sha256) $jarName

foreach ($botRel in $RequiredBots) {
    $prop = $manifest.bots.PSObject.Properties[$botRel]
    if (!$prop -or ![string]$prop.Value) {
        throw "Manifest is missing integrity pin for $botRel. Extract the complete 0.4 package again."
    }
    Assert-Sha256 (Join-Path $PackageDir $botRel) ([string]$prop.Value) "bot executable $botRel"
}

if ($GameData -and (!$haveData -or $CheckOnly)) {
    try {
        Assert-GameData $GameData
        Assert-GameDataRevision $GameData
    } catch {
        throw "$($_.Exception.Message) Choose the matching unpacked folder with -GameData or run again with -DownloadGameData instead."
    }
}

if (!$JavaLibraries -or !(Test-Path -LiteralPath $JavaLibraries -PathType Container)) {
    throw 'Pinned runtime library directory not found. Pass -JavaLibraries <path>.'
}
foreach ($dep in $manifest.dependencies) {
    $depName = [string]$dep.name
    Assert-Sha256 (Join-Path $JavaLibraries $depName) ([string]$dep.sha256) "library $depName"
}

$requiredLaunchers = @('Launch-Unified.ps1', 'Play-MMBot-Arena.cmd')
foreach ($launcher in $requiredLaunchers) {
    $path = Join-Path $PackageDir $launcher
    if (!(Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing required file: $path. Extract the complete 0.4 package again." }
}
$settings = Join-Path $InstallDir 'mmconf'
if (!(Test-Path -LiteralPath $settings)) { $settings = Join-Path $PackageDir 'Runtime/mmconf' }
$repairs = @()
foreach ($item in @('skins/defaultSkin.xml', 'milestoneReleases.yml')) {
    $path = Join-Path $settings $item
    if (!(Test-Path -LiteralPath $path) -and (Test-Path -LiteralPath $settings -PathType Container) -and
        !(Test-Link $settings) -and !(Test-Link (Split-Path -Parent $path))) {
        $source = Join-Path (Join-Path $PackageDir 'Runtime/mmconf') $item
        if (Test-Path -LiteralPath $source -PathType Leaf) {
            $repairs += @{ source=$source; destination=$path }
            continue
        }
    }
    if (!(Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing configuration asset: $path. Restore it from Runtime/mmconf in the extracted package." }
}

$dataUrl = "https://github.com/MegaMek/mm-data/archive/$($data.commit).zip"
$dataSize = "about $($data.download_mb) MB to download, $([math]::Round($data.bytes / 1MB)) MB unpacked"
# The longest path inside the data folder has 160 characters, and it is unpacked in a folder with 9 more.
$longPaths = Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\FileSystem' -Name LongPathsEnabled -ErrorAction SilentlyContinue
if ($InstallDir.Length -gt 88 -and !($longPaths -and $longPaths.LongPathsEnabled)) {
    throw "The install folder's path is too long for Windows: $InstallDir. Choose a shorter one with -InstallDir."
}

foreach ($old in @(Get-ChildItem -LiteralPath $InstallDir -Directory -Filter 'gd-*' -ErrorAction SilentlyContinue)) {
    Write-Host "Check this folder for files from an earlier installation attempt: $($old.FullName)"
}

function New-WorkFolder {
    $base = if ($CheckOnly) { [IO.Path]::GetTempPath() } else { $InstallDir }
    do { $folder = Join-Path $base ('gd-' + [Guid]::NewGuid().ToString('N').Substring(0, 6)) } while (Test-Path -LiteralPath $folder)
    [void][IO.Directory]::CreateDirectory($folder)
    return $folder
}

function Remove-WorkFolder([string]$Folder) {
    $inside = Join-Path $Folder 'data'
    if (Test-Link $inside) { [IO.Directory]::Delete($inside, $false) }
    Remove-Item -LiteralPath $Folder -Recurse -Force -ErrorAction SilentlyContinue
}

function Complete-GameData([string]$Folder, [string]$Origin) {
    if ($replaceData) {
        $previous = Join-Path $InstallDir ('data-previous-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '-' + [Guid]::NewGuid().ToString('N').Substring(0, 6))
        [IO.Directory]::Move($dstData, $previous)
    }
    try {
        [IO.Directory]::Move($Folder, $dstData)
        try {
            $mark = Join-Path (Split-Path -Parent $Folder) 'revision.txt'
            [IO.File]::WriteAllText($mark, $Origin + [Environment]::NewLine)
            if ([IO.File]::Exists($dataMark)) { [IO.File]::Replace($mark, $dataMark, "$mark.old") }
            else { [IO.File]::Move($mark, $dataMark) }
        }
        catch { [IO.Directory]::Move($dstData, $Folder); throw }
    } catch {
        if ($replaceData) { [IO.Directory]::Move($previous, $dstData) }
        throw
    }
    if ($linkedData) {
        Write-Host "Your old link is now at $previous. The folder it points to is unchanged."
    } elseif ($replaceData) {
        Write-Host "Your previous game data is in $previous"
        Write-Host 'Any units and maps you added are in that folder. Copy out what you want to keep, then you can delete it.'
    }
}

function Get-GameData {
    $curl = Join-Path $env:SystemRoot 'System32\curl.exe'
    $tar = Join-Path $env:SystemRoot 'System32\tar.exe'
    foreach ($tool in @($curl, $tar)) {
        if (!(Test-Path -LiteralPath $tool -PathType Leaf)) { throw "Missing $tool. Pass -GameData <path> instead." }
    }
    $base = if ($CheckOnly) { [IO.Path]::GetTempPath() } else { $InstallDir }
    $root = [IO.Path]::GetPathRoot([IO.Path]::GetFullPath($base))
    $needed = 1.2 * ($data.bytes + $data.download_mb * 1MB)
    if ($root -match '^[A-Za-z]:' -and ([IO.DriveInfo]::new($root)).AvailableFreeSpace -lt $needed) {
        throw "Not enough free space on $root for the game data ($dataSize). Free some space and run this again."
    }
    $work = New-WorkFolder
    try {
        $zip = Join-Path $work 'mm-data.zip'
        # GitHub cannot continue a broken download of this file, so each try starts again.
        foreach ($try in 1..3) {
            Write-Host "Downloading $dataUrl ..."
            & $curl --fail --location --proto '=https' --proto-redir '=https' --connect-timeout 30 --speed-limit 1000 --speed-time 60 --output $zip $dataUrl
            if ($LASTEXITCODE -eq 0) { break }
            if ($try -eq 3) { throw "The game data could not be downloaded (curl error $LASTEXITCODE). Try again later, or pass -GameData <path>." }
            Write-Host "The download stopped (curl error $LASTEXITCODE). Trying again."
        }

        # GitHub writes the commit into the ZIP's comment, its last 40 bytes.
        $stream = [IO.File]::OpenRead($zip)
        try {
            $tail = New-Object byte[] 40
            if ($stream.Length -gt 40) {
                [void]$stream.Seek(-40, [IO.SeekOrigin]::End)
                [void]$stream.Read($tail, 0, 40)
            }
        } finally { $stream.Dispose() }
        if ([Text.Encoding]::ASCII.GetString($tail) -cne $data.commit) { throw 'The downloaded file is not the expected version of the game data. Try again or pass -GameData "path".' }

        Write-Host 'Unpacking the game data ...'
        & $tar -xf $zip -C $work --strip-components 1 "mm-data-$($data.commit)/data"
        if ($LASTEXITCODE -ne 0) { throw "The game data could not be unpacked (tar error $LASTEXITCODE). Try again or pass -GameData <path>." }
        $new = Join-Path $work 'data'
        if (!(Test-Path -LiteralPath $new -PathType Container)) { throw 'No game data in the download. Try again or pass -GameData <path>.' }
        $count = 0
        $bytes = 0
        foreach ($file in ([IO.DirectoryInfo]::new($new)).EnumerateFiles('*', [IO.SearchOption]::AllDirectories)) {
            $count++
            $bytes += $file.Length
        }
        if ($count -ne $data.files -or $bytes -ne $data.bytes) {
            throw "The game data is incomplete: $count files with $bytes bytes, expected $($data.files) with $($data.bytes). Try again or pass -GameData <path>."
        }
        try {
            Assert-GameData $new
            Assert-GameDataRevision $new
        } catch { throw "The downloaded game data failed verification. Try again or pass -GameData <path>. $($_.Exception.Message)" }
        if (!$CheckOnly) { Complete-GameData $new "mm-data $($data.commit)" }
    } finally {
        Remove-WorkFolder $work
    }
}

if ($CheckOnly) {
    if (!$GameData -and $DownloadGameData) { Get-GameData }
    elseif (!$GameData) {
        Write-Output "$dataMessage Run without -CheckOnly to download it ($dataSize), or pass -GameData <path>."
        exit 1
    }
    Write-Output "INSTALL-CHECKONLY-OK version=$ReleaseVersion installDir=$InstallDir java=$JavaHome libs=$($manifest.dependencies.Count) bots=$($RequiredBots.Count)"
    exit 0
}

if (!$GameData) {
    Write-Host "$dataMessage It can be downloaded from MegaMek's public repository:"
    Write-Host "  $dataUrl"
    Write-Host "  $dataSize"
    if (!$DownloadGameData) {
        Write-Host 'Download it now? (Y/N) ' -NoNewline
        if ((Read-Host) -notmatch '^\s*y(es)?\s*$') {
            Write-Output 'Nothing was installed. To use a data folder you have, add -GameData "path".'
            exit 1
        }
    }
    [void][IO.Directory]::CreateDirectory($InstallDir)
    Get-GameData
    $replaceData = $false
    $GameData = $dstData
}

Write-Output "Installing MMBot Arena $ReleaseVersion into $InstallDir ..."
$dstBots = Join-Path $InstallDir 'bots'
$dstLib  = Join-Path $InstallDir 'lib'
$dstHome = Join-Path $InstallDir 'home'
foreach ($d in @($InstallDir, $dstBots, $dstLib, $dstHome)) {
    [void][IO.Directory]::CreateDirectory($d)
}

# Remove the libraries that the version installed here before had listed in its manifest.json and this one does not have.
# A file that is not in that list, or was changed since, stays. One that is in use stays too: the launcher ignores it.
$dstManifest = Join-Path $InstallDir 'manifest.json'
$oldLibraries = @()
if ((Test-Path -LiteralPath $dstManifest -PathType Leaf) -and !(Test-Link $dstLib)) {
    try {
        $oldLibraries = @((Get-Content -LiteralPath $dstManifest -Raw -Encoding UTF8 | ConvertFrom-Json).dependencies |
            Where-Object { $_.sha256 -and $_.name -match '^[^\\/:]+\.jar$' })
    } catch {
        Write-Verbose "No list of the old libraries: $($_.Exception.Message)"
    }
}
$newNames = @($manifest.dependencies | ForEach-Object { [string]$_.name })
$srcRuntime = Join-Path $PackageDir 'Runtime'
$dstMmConf = Join-Path $InstallDir 'mmconf'
if ((Test-Path -LiteralPath (Join-Path $srcRuntime 'mmconf') -PathType Container) -and !(Test-Path -LiteralPath $dstMmConf)) {
    Copy-Item -LiteralPath (Join-Path $srcRuntime 'mmconf') -Destination $dstMmConf -Recurse
}
# A previous copy of mmconf may have stopped part way through. Never replace an existing setting.
foreach ($repair in $repairs) {
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $repair.destination))
    [IO.File]::Copy($repair.source, $repair.destination, $false)
}
if ($replaceData -or (Test-Link $dstData) -or !(Test-Path -LiteralPath $dstData)) {
    Write-Host 'Copying the game data ...'
    $work = New-WorkFolder
    try {
        Copy-Item -LiteralPath $GameData -Destination (Join-Path $work 'data') -Recurse
        try {
            Assert-GameData (Join-Path $work 'data')
            Assert-GameDataRevision (Join-Path $work 'data')
        } catch { throw "The copy failed verification. Check -GameData or use -DownloadGameData. $($_.Exception.Message)" }
        Complete-GameData (Join-Path $work 'data') "copied from $GameData"
    } finally {
        Remove-WorkFolder $work
    }
}
# MegaMek reads again only the unit files newer than its list of units, so after an update it would keep the values that
# the old version worked out. Without the list it makes a new one at the next start.
# One that came with -GameData goes too: it names the files of the folder it was made in, and every unit would be there twice.
$unitCache = Join-Path $dstData 'mekfiles\units.cache'
if ((Test-Path -LiteralPath $unitCache -PathType Leaf) -and !(Test-Link $unitCache) -and
    !(Test-Link (Split-Path -Parent $unitCache))) {
    Remove-Item -LiteralPath $unitCache -Force
}

$installedManifest = [ordered]@{
    version      = $ReleaseVersion
    jar          = $jarName
    java_exe     = (Get-Item -LiteralPath (Join-Path $JavaHome 'bin/java.exe')).FullName
    jar_sha256   = [string]$manifest.jar_sha256
    bots         = $manifest.bots
    dependencies = $manifest.dependencies
}
# Only program files are replaced. Stage every file on this volume and verify the staged bytes.
$stage = Join-Path $InstallDir ('.update-' + [Guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($stage)
$files = New-Object Collections.ArrayList
function Stage-Program([string]$source, [string]$relative, [string]$pin) {
    $path = Join-Path $stage ([string]$files.Count)
    [IO.File]::Copy($source, $path)
    Assert-Sha256 $path $pin $relative
    [void]$files.Add(@{ new=$path; live=(Join-Path $InstallDir $relative); backup="$path.old" })
}
Stage-Program $srcJar $jarName $manifest.jar_sha256
foreach ($bot in $RequiredBots) {
    Stage-Program (Join-Path $PackageDir $bot) $bot $manifest.bots.PSObject.Properties[$bot].Value
}
foreach ($dep in $manifest.dependencies) {
    Stage-Program (Join-Path $JavaLibraries $dep.name) "lib/$($dep.name)" $dep.sha256
}
$launchers = $requiredLaunchers + @('README.txt', 'LICENSE-GPLv3.txt', 'THIRD-PARTY-NOTICES.txt', 'LIBRARIES.md', 'BOT_SUPPORT.md')
foreach ($launcher in $launchers) {
    $source = Join-Path $PackageDir $launcher
    if ($requiredLaunchers -contains $launcher -or (Test-Path -LiteralPath $source -PathType Leaf)) { Stage-Program $source $launcher (Get-Sha256Hex $source) }
}
$next = Join-Path $stage 'manifest.json'
[IO.File]::WriteAllText($next, ($installedManifest | ConvertTo-Json -Depth 6), (New-Object Text.UTF8Encoding($false)))
[void]$files.Add(@{ new=$next; live=$dstManifest; backup="$next.old" })
$complete = $false
$installed = 0
try {
    foreach ($file in $files) {
        if ([IO.File]::Exists($file.live)) {
            [IO.File]::Replace($file.new, $file.live, $file.backup)
        } else {
            [IO.File]::Move($file.new, $file.live)
        }
        $installed++
    }
    $result = & (Join-Path $InstallDir 'Launch-Unified.ps1') -CheckOnly
    if ($LASTEXITCODE -ne 0 -or !($result -match '^CHECKONLY-OK ')) { throw 'The launcher check failed. Close the game and try again, or choose another -InstallDir.' }
    $complete = $true
} finally {
    if (!$complete) {
        for ($i=$installed-1; $i -ge 0; $i--) {
            $file = $files[$i]
            if ([IO.File]::Exists($file.backup)) {
                [IO.File]::Copy($file.backup, $file.live, $true)
            } else {
                [IO.File]::Delete($file.live)
            }
        }
    }
}
foreach ($file in $files) { [IO.File]::Delete($file.backup) }
[IO.Directory]::Delete($stage, $false)

foreach ($dep in $oldLibraries) {
    $oldFile = Join-Path $dstLib $dep.name
    if ($newNames -notcontains $dep.name -and (Test-Path -LiteralPath $oldFile -PathType Leaf) -and
        !(Test-Link $oldFile) -and (Get-Sha256Hex $oldFile) -ceq $dep.sha256) {
        Remove-Item -LiteralPath $oldFile -Force -ErrorAction SilentlyContinue
    }
}

$srcLicenses = Join-Path $PackageDir 'licenses'
if (Test-Path -LiteralPath $srcLicenses -PathType Container) {
    $dstLicenses = Join-Path $InstallDir 'licenses'
    [void][IO.Directory]::CreateDirectory($dstLicenses)
    Get-ChildItem -LiteralPath $srcLicenses -File | Copy-Item -Destination $dstLicenses -Force
}

# For later versions: every file of this version. Those of mmconf are the defaults it came with; an mmconf that was
# already here is kept as it was.
$packageRoot = (Get-Item -LiteralPath $PackageDir).FullName.TrimEnd('\')
$shipped = @(@($jarName) + $RequiredBots + $launchers | ForEach-Object { Join-Path $packageRoot $_ })
foreach ($folder in @('licenses', 'Runtime\mmconf')) {
    $folder = Join-Path $packageRoot $folder
    if (Test-Path -LiteralPath $folder -PathType Container) {
        $shipped += @(Get-ChildItem -LiteralPath $folder -File -Recurse | ForEach-Object { $_.FullName })
    }
}
$lines = @(foreach ($file in $shipped) {
    if (Test-Path -LiteralPath $file -PathType Leaf) {
        $relative = $file.Substring($packageRoot.Length + 1).Replace('\', '/') -creplace '^Runtime/', ''
        "$(Get-Sha256Hex $file)  $relative"
    }
}) + @($manifest.dependencies | ForEach-Object { "$($_.sha256)  lib/$($_.name)" })
[IO.File]::WriteAllText((Join-Path $InstallDir 'installed-files.sha256'), (($lines -join "`n") + "`n"))

function New-ShortcutIcon([string]$Path) {
    Add-Type -AssemblyName System.Drawing
    $navy = [Drawing.Color]::FromArgb(24, 34, 47)
    $gold = [Drawing.Color]::FromArgb(226, 176, 62)
    $points = { param($list) foreach ($p in $list) { New-Object Drawing.PointF $p[0], $p[1] } }
    $hex = & $points @(@(250, 128), @(189, 234), @(67, 234), @(6, 128), @(67, 22), @(189, 22))
    $crown = & $points @(@(66, 172), @(58, 98), @(98, 134), @(128, 78), @(158, 134), @(198, 98), @(190, 172))
    $sizes = 16, 32, 48, 256
    $images = foreach ($size in $sizes) {
        $bmp = New-Object Drawing.Bitmap $size, $size
        $g = [Drawing.Graphics]::FromImage($bmp)
        $g.SmoothingMode = 'AntiAlias'
        $g.ScaleTransform($size / 256, $size / 256)
        $fill = New-Object Drawing.SolidBrush $gold
        $g.FillPolygon((New-Object Drawing.SolidBrush $navy), [Drawing.PointF[]]$hex)
        $g.DrawPolygon((New-Object Drawing.Pen $gold, 12), [Drawing.PointF[]]$hex)
        $g.FillPolygon($fill, [Drawing.PointF[]]$crown)
        $g.FillRectangle($fill, 66, 182, 124, 16)
        foreach ($tip in @(58, 98), @(128, 78), @(198, 98)) { $g.FillEllipse($fill, $tip[0] - 11, $tip[1] - 11, 22, 22) }
        $g.Dispose()
        $png = New-Object IO.MemoryStream
        $bmp.Save($png, [Drawing.Imaging.ImageFormat]::Png)
        $bmp.Dispose()
        , $png.ToArray()
    }
    # An .ico file whose pictures are PNGs: a 6-byte header, 16 bytes for each picture, then the pictures.
    $out = New-Object IO.BinaryWriter ([IO.File]::Create($Path))
    try {
        $out.Write([uint16]0); $out.Write([uint16]1); $out.Write([uint16]$images.Count)
        $offset = 6 + 16 * $images.Count
        for ($i = 0; $i -lt $images.Count; $i++) {
            $side = [byte]($sizes[$i] % 256)
            $out.Write($side); $out.Write($side); $out.Write([byte]0); $out.Write([byte]0)
            $out.Write([uint16]1); $out.Write([uint16]32); $out.Write([uint32]$images[$i].Length); $out.Write([uint32]$offset)
            $offset += $images[$i].Length
        }
        foreach ($image in $images) { $out.Write([byte[]]$image) }
    } finally { $out.Dispose() }
}

$shortcut = !$SkipShortcut
if ($shortcut -and $PSBoundParameters.Count -eq 0) {
    $shortcut = (Read-Host 'Create a Desktop shortcut? (Y/N)') -match '^\s*y(es)?\s*$'
}
if ($shortcut) {
    $desktop = [Environment]::GetFolderPath('Desktop')
    $shortcutPath = Join-Path $desktop 'MMBot Arena.lnk'
    $shell = New-Object -ComObject WScript.Shell
    $sc = $shell.CreateShortcut($shortcutPath)
    $sc.TargetPath = Join-Path $InstallDir 'Play-MMBot-Arena.cmd'
    $sc.WorkingDirectory = $InstallDir
    $sc.Description = 'MMBot Arena 0.4 with two new bots'
    try {
        $iconPath = Join-Path $InstallDir 'MMBot-Arena.ico'
        New-ShortcutIcon $iconPath
        $sc.IconLocation = "$iconPath,0"
    } catch {
        Write-Verbose "No icon: $($_.Exception.Message)"
    }
    $sc.Save()
}

Write-Output ''
Write-Output "MMBot Arena 0.4 is installed in $InstallDir"
if ($shortcut) {
    Write-Output 'Start it with the "MMBot Arena" shortcut on your Desktop, or with Play-MMBot-Arena.cmd in that folder.'
} else {
    Write-Output 'Start it with Play-MMBot-Arena.cmd in that folder.'
}
