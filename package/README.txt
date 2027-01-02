MMBot Arena 0.4 for Windows
===========================

This is an unofficial build. Report problems to nubattlevalue@gmail.com,
not to the MegaMek team.

MegaMek, with our patches applied to more closely implement Core Rulebook
changes, and two new computer opponents:
  Queen v0.4       decides faster than Council
  Council v0.4     searches more and takes longer to decide

Queen and Council use up to 8 processor cores and leave 2 free. To limit them,
set the environment variable MEGAMEK_BOT_THREADS to a number from 1 to 8.

MegaMek's own bot is here as Princess Original, and with corrections as Princess
Fixed. Princess Fixed also plays any turn that the new bots do not support. In a
default game Princess Fixed keeps MegaMek's usual bot settings, for example
Forced Withdrawal on.

One default differs from MegaMek: Ejected Crews Flee is on, so ejected pilots
leave the map at once. With a pilot on the map, Princess Fixed plays the pilot's
turns and some of the new bots' firing turns. You can turn it off in the game
options.

Limits of the new bots
----------------------
They play Meks: 4,259 of MegaMek's 4,306 designs, tripods, superheavies and
IndustrialMeks included. Before the game starts the lobby lists what does not
fit:

- Queen and Council move and fire their own combat vehicles, VTOLs and battle
  armor. Princess Fixed plays their conventional infantry and ProtoMeks and flies
  their fighters. Queen and Council fight all of them on the map.
- Land-Air Meks, QuadVees, a few designs with rare gear, and Meks with ammunition
  the new bots do not know: Princess Fixed plays those too.
- Buildings: the new bots enter them, stand on roofs and shoot them down.
- The bots cross bridges and pass under them. On unusual terrain they can choose
  from a shorter list of legal moves.
- You can play with any number of units and on maps of any size. Allies and
  observers can join. With hidden units Princess Fixed plays until the first
  initiative with all the hidden units revealed and visible to the bot.
- The bots can fire simultaneously with several players or individual initiative.
  Princess Fixed plays simultaneous deployment and simultaneous physical attacks.
- In storms the bots count rain, wind and cold but ignore lightning.
  They allow for known minefields. They leave out most TacOps and RPG rules.
  Princess Fixed plays turns they cannot handle.

The full list of what the bots can and cannot play is in BOT_SUPPORT.md.

With Double Blind on, Princess Fixed plays the whole game for Queen and Council.
The host can save and reload the game. Other players cannot download a save.

The bots report problems with a turn in the game's chat.

If a player leaves, type /skip or use /replacePlayer to go on.

You need
--------
1. Windows 10 or 11, 64-bit
2. 64-bit Java 21. If you do not have it, run
     winget install EclipseAdoptium.Temurin.21.JRE
3. MegaMek's game data. You do not need MegaMek itself: the installer offers to
   download the data from MegaMek's public repository on GitHub (about
   620 MB, 923 MB on disk).

Install
-------
Compare the download with SHA256SUMS.txt:

  Get-FileHash .\MMBot-Arena-0.4-Windows.zip

Close the game before upgrading. Extract the ZIP, open PowerShell there and run:

  .\Install-MMBot-Arena.cmd

It installs to %LOCALAPPDATA%\MMBot Arena. It contacts GitHub only if you say yes
to the download of the game data. If that download breaks off, it starts again
from the beginning.

Options:
  -GameData "path"     Copy this unpacked MegaMek data folder instead. The data of
                       another MegaMek version may not work.
  -DownloadGameData    Download the game data without asking
  -InstallDir "path"   Install to another folder
  -JavaHome "path"     Use this Java 21
  -SkipShortcut        Do not create a Desktop shortcut
  -CheckOnly           Check everything without installing

Play
----
Double-click "MMBot Arena" on the Desktop, or run Play-MMBot-Arena.cmd in the
installed folder.

Remove
------
Delete the installed folder and the Desktop shortcut. Game Logs are in
%LOCALAPPDATA%\MMBot Arena\Game Log, also if you installed to another folder,
unless you chose another one.

Game Log (optional)
-------------------
The first time a board opens, MMBot Arena asks whether to record your games.
Nothing is recorded or sent unless you say yes. Recording and sending are
separate choices, and both start off. If you turn recording on, your games are
recorded, including games with other people. They are told in chat. The log
supports Core Rules games with any number of units and sides. It stays off with
Double Blind, hidden units or simultaneous movement.

A log holds the map, game options, unit designs, pilot skills, positions, armor,
heat, weapons and damage, moves and attacks you could see, the bots' decisions,
the version of the bots, and flags you add. A disconnect or a loaded game can
leave gaps. In games with other people that includes their units. Unit and map names are included. A custom Mek or map is sent with an
anonymous ID and technical data. Logs are anonymous: they carry a random ID, never
player names, pilot names or chat. The ID stays the same until you choose a new
one. Flags and notes you add go in exactly as typed.

Logs are saved in the folder shown at the bottom of the Game Log window. Delete
the files there to delete the logs on your computer.

If you turn on "Submit logs to server", the game sends logs that fit the size
limits to logs.nubattlevalue.com when recording ends. Sent logs are kept indefinitely and used as labelled training data for
bots. To have yours removed, write to nubattlevalue@gmail.com with your random
ID (Game Log window, "Copy ID"; older IDs are in old-ids.txt in the log folder).
The log collector does not store your IP
address. A log that could not be sent stays on your computer and is not sent
again automatically. Logs too large to send stay on your computer.

To change your choice: View -> Game Log (Ctrl+Shift+L) while a board is open.
To keep one match out, press "Do not record this match" in that window, which
removes everything since you joined the lobby. If you left the game and
rejoined, the original section of the log will still be saved under a separate
file and must be deleted separately. Your next game is recorded again.
To run without the Game Log: Play-MMBot-Arena.cmd -NoGameLog

Licenses and source
-------------------
The licenses are in LICENSE-GPLv3.txt, THIRD-PARTY-NOTICES.txt, LIBRARIES.md and
the licenses folder. The source code is in MMBot-Arena-0.4-Source.zip, offered
beside this download. It also holds the bots' results (RESULTS.md) and the single
changes that make Princess Fixed (princess-fixes).
