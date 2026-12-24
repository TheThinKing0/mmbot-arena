# Source code of MMBot Arena 0.1.2

This archive and MegaMek's public repository hold everything needed to build the packages for Windows,
macOS and Linux.

This is a modified version of MegaMek, changed in December 2026. It is not an official MegaMek release.

## Licence

The combined work is under the GNU General Public License, version 3 (`LICENSE-GPLv3.txt`). That includes the bot
programs, whose simulator contains code derived from MegaMek. Other notices are in `THIRD-PARTY-NOTICES.txt` and
`LIBRARIES.md`. MegaMek's text resources and game data are under Creative Commons BY-NC-SA 4.0. No game data is included
here.

## Contents

| Path | What |
|---|---|
| `core-patch/` | The 168 changes to MegaMek and the scripts that apply them. `core-patch/README.md` lists the changes |
| `princess-fixes/` | The changes that make Princess Fixed, one patch each. The files in `java/` already contain them |
| `java/` | The JAR's own files: bots, lobby and Game Log. A file here replaces MegaMek's of the same name |
| `rust/` | The bot programs. `rust/README.md` says how they differ. It also names Pretender, a third one from the same code that is not in this release |
| `rust/play/` | Games between two bots without MegaMek, a starter bot and how to write your own: `rust/play/README.md` |
| `package/` | Launcher, installer, licence files, README and `BOT_SUPPORT.md` for Windows |
| `unix/` | The build for macOS and Linux, with its scripts and README |
| `tests/` | The lobby test. It needs an installed package with game data |
| `RESULTS.md` | How the bots did against each other |
| `build.py`, `inputs.json` | The Windows build, and the hashes it checks |

Some files in `java/` are modified copies of MegaMek files.

## Build

You need Windows x64, Git, Python 3.10 or later, a Java 21 JDK and Rust for `x86_64-pc-windows-gnu`. The release was
built with Eclipse Temurin-21.0.13.1+2 and:

```text
rustc 1.100.1 (20ddd0171 2026-11-25)
binary: rustc
commit-hash: 20ddd01716a87c0fcf06ae4752d85a4abc15bcdf
commit-date: 2026-11-25
host: x86_64-pc-windows-gnu
release: 1.100.1
LLVM version: 23.1.5
```

Move the contents of this folder to a short path without spaces, here `C:\src`, and use PowerShell.

1. Get MegaMek at commit `0ac3c79d3818d11e37341186fe885e2119ddd973`, apply the changes, put mm-data beside it, and build:

   ```powershell
   cd C:\src
   powershell -ExecutionPolicy Bypass -File .\core-patch\make-patched.ps1 -Clone C:\src\core
   git clone https://github.com/MegaMek/mm-data.git C:\src\core\mm-data
   git -C C:\src\core\mm-data checkout 8780a2d67bca66c4dde64255a7fc6b241eb67795
   cd C:\src\core\megamek
   .\gradlew.bat -I C:\src\runtime-libraries.gradle :megamek:jar :megamek:copyRuntimeLibraries
   ```

2. Build the bots and the Windows package:

   ```powershell
   cd C:\src
   python build.py --core C:\src\core\megamek --libs C:\src\core\runtime-libraries --jdk $env:JAVA_HOME --out C:\src\out
   ```

`C:\src\out\package` has the same layout as the download and installs the same way.

3. For macOS and Linux, get Zig 0.17.1 from https://ziglang.org/, unpack it to `C:\zig`, and set `RUSTUP_HOME` to your
   rustup folder, usually `$HOME\.rustup`. These programs are built on Windows too, after step 2:

   ```powershell
   cd C:\src
   $env:RUSTUP_HOME = "$HOME\.rustup"
   rustup toolchain install 1.100.1-x86_64-pc-windows-gnu
   rustup target add --toolchain 1.100.1-x86_64-pc-windows-gnu x86_64-unknown-linux-gnu aarch64-apple-darwin x86_64-apple-darwin
   python unix\build_unix_bots.py --zig C:\zig\zig.exe --toolchain 1.100.1-x86_64-pc-windows-gnu --out C:\src\unix-bots
   python unix\stage_unix.py --kit C:\src\out\package --bots C:\src\unix-bots --zig C:\zig --java-home $env:JAVA_HOME --out C:\src\unix-out
   ```

## Changing it

Edit `rust/` or `java/` and run step 2 again. `build.py` writes the hashes of the new bot programs into the JAR, which
accepts no others. If you changed MegaMek or a library, add `--allow-differences`.

## Comparing with the release

This is for Windows. With the same compilers the JAR's contents are identical except for the build date in the manifest and the program hashes
in `LeagueSeat.class`. The bot programs differ only in the time stamp and checksum of the Windows header.
