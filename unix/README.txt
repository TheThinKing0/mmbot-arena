@TITLE@

@INTRO@

You need
--------
1. macOS 11 or newer (Apple silicon or Intel), or 64-bit Linux on an Intel or
   AMD processor with glibc 2.17 or newer
2. 64-bit Java 21
     macOS:           the .pkg from https://adoptium.net/temurin/releases/?version=21
     Debian, Ubuntu:  sudo apt install openjdk-21-jre
     Fedora:          sudo dnf install java-21-openjdk
3. MegaMek's game data. You do not need MegaMek itself: the installer offers to
   download the data from MegaMek's public repository on GitHub
   (about @DOWNLOAD_MB@ MB, @UNPACKED_MB@ MB on disk).

Install
-------
Close the game before upgrading. In a terminal, in the folder with the download
and SHA256SUMS-unix.txt, run:

  shasum -a 256 -c SHA256SUMS-unix.txt
  tar -xzf @ARCHIVE_ROOT@-Unix.tar.gz
  bash @ARCHIVE_ROOT@/install.sh

If Linux has no shasum, use sha256sum -c SHA256SUMS-unix.txt.

It installs to "~/Library/Application Support/@PRODUCT@" on macOS and to
~/.local/share/@LINUX_NAME@ on Linux, without administrator rights.
It contacts GitHub only if you say yes to the download of the game data.

Options:
  --game-data PATH       Copy this unpacked MegaMek data folder instead of
                         downloading. The data of another MegaMek version may not
                         work.
  --download-game-data   Download the game data without asking
  --install-dir PATH     Install to another folder
  --java-home PATH       Use this Java 21
  --shortcut             Add "@PRODUCT@" to the Desktop (macOS) or to the
                         applications menu (Linux)
  --check-only           Check everything without installing

macOS: the bot programs are not signed by an Apple developer. If you downloaded
with a browser, macOS marks the files and would refuse to start them. The
installer then stops and shows the command that removes the mark:

  xattr -dr com.apple.quarantine @ARCHIVE_ROOT@

A download made with curl in Terminal is not marked.

Play
----
Run play.sh in the installed folder. The installer shows the full command.

Remove
------
Delete the installed folder and the shortcut. Game Logs are in the folder "Game Log"
inside the installed folder unless you chose another one.

Game Log (optional)
-------------------
@GAME_LOG@

Licenses and source
-------------------
The licenses are in LICENSE-GPLv3.txt, THIRD-PARTY-NOTICES.txt, LIBRARIES.md and
the licenses folder. The source code is in @ARCHIVE_ROOT@-Source.zip, offered
beside this download. It also holds the bots' results (RESULTS.md) and the single
changes that make Princess Fixed (princess-fixes).
