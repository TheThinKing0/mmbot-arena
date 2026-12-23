MMBot Arena 0.1 for Windows
===========================

This is an unofficial build. Report problems to nubattlevalue@gmail.com,
not to the MegaMek team.

MegaMek, patched to be closer to the 2026 BattleTech Core Rulebook, with two
new computer opponents:
  Queen v0.1       fast
  Council v0.1     stronger, slower

Council uses up to 8 processor cores and leaves 2 free. To limit it, set the
environment variable MEGAMEK_BOT_THREADS to a number from 1 to 8.

MegaMek's own bot is here as Princess Original, and with corrections as Princess
Fixed. Princess Fixed also plays any turn that the new bots do not support. In a
default game Princess Fixed keeps MegaMek's usual bot settings, for example
Forced Withdrawal on.

One default differs from MegaMek: Ejected Crews Flee is on, so ejected pilots
leave the map at once. With a pilot on the map, Princess Fixed plays many of the
new bots' turns. You can turn it off in the game options.

Limits of the new bots
----------------------
They play two-legged 'Mechs only, on ordinary ground, in the designs they were
tested with. Before the game starts the lobby lists what does not fit:

- A quad, LAM, tripod or untested design on either side: Princess Fixed plays the
  new bots' whole side.
- A vehicle, VTOL, infantry, battle armor, ProtoMek or fighter on either side:
  Princess Fixed plays many of their turns, and the new bots do not attack it.
- A board with terrain they do not know: Princess Fixed plays the whole game for
  them. They know light and heavy woods, rough ground, water, roads, pavement,
  ice, fire and smoke. They do not know buildings, bridges, rubble, jungle, low or
  ultra woods, ultra rough, rapids, fields, swamp, mud, sand, snow, magma and
  other special terrain. About 700 of MegaMek's 2,400 boards suit them; the lobby
  names what it finds on yours.
- The new bots play games with up to eight 'Mechs, both sides together, for
  example four against four. Destroyed 'Mechs and reinforcements count. In a
  larger game Princess Fixed plays all their turns.
- They play with one player on each of two sides. With more players, or with
  hidden units, Princess Fixed plays the whole game for them. Others may watch.
- Night, weather, wind, gravity and other planetary conditions, minefields, and
  most optional rules: the new bots are not told. They play as in an ordinary
  game, and Princess Fixed plays the turns they cannot.
- With the deployment zone "Any", Princess Fixed places the new bots' units.
- When a bot starts at the map's edge its units walk on, and Princess Fixed plays
  the first round for them.

With Double Blind on, a game with a new bot does not start.

A line in the game's chat says when Princess Fixed plays for them, and why.

If a player leaves, type /skip or use /replacePlayer to go on.

Princess Fixed also plays a turn when a unit uses a blown-off limb as a club,
when a loose limb lies in the hex, and when an enemy spots for indirect fire
without firing itself.

You need
--------
1. Windows 10 or 11, 64-bit
2. 64-bit Java 21. If you do not have it, run
     winget install EclipseAdoptium.Temurin.21.JRE
3. MegaMek's game data. You do not need MegaMek itself: the installer offers to
   download the data from MegaMek's public repository on GitHub (about
   620 MB, 925 MB on disk).

Install
-------
Compare the download with SHA256SUMS.txt:

  Get-FileHash .\MMBot-Arena-0.1-Windows.zip

Extract it, open PowerShell in the extracted folder and run:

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
%LOCALAPPDATA%\MMBot Arena\Game Log, also if you installed to another folder.

Game Log (optional)
-------------------
The first time a board opens, MMBot Arena asks whether to record your games.
Nothing is recorded or sent unless you say yes. Recording and sending are
separate choices, and both start off. If you turn recording on, every game you
play is recorded, including games with other people. They are told in chat.

A log holds the map, game options, each Mek's design, pilot skills, position,
armor, heat, weapons and damage, every unit's moves and declared attacks, the
bots' decisions, and flags you add. In games with other people that includes
their units. Unit and map names are included, also custom ones. Logs are anonymous: they carry a random ID,
never player names, pilot names or chat. The ID stays the same until you choose
a new one. Flags and notes you add go in exactly as typed.

Logs are saved in the folder shown at the bottom of the Game Log window. Delete
the files there to delete the logs on your computer.

If you turn on "Submit logs to server", each log goes to logs.nubattlevalue.com
when the game ends. Sent logs are kept indefinitely and used as labelled training data for
bots. To have yours removed, write to nubattlevalue@gmail.com with your random
ID (Game Log window, "Copy ID"; older IDs are in old-ids.txt in the log folder).
The log collector does not store your IP
address. A log that could not be sent stays on your computer and is not sent
again automatically. Very long games can be too large to save as a ZIP or send.

To change your choice: View -> Game Log (Ctrl+Shift+L) while a board is open.
To keep one match out, press "Do not record this match" in that window: what was
recorded of it is deleted, and your next game is recorded again.
To run without the Game Log: Play-MMBot-Arena.cmd -NoGameLog

Licenses and source
-------------------
The licenses are in LICENSE-GPLv3.txt, THIRD-PARTY-NOTICES.txt, LIBRARIES.md and
the licenses folder. The source code is in MMBot-Arena-0.1-Source.zip, offered
beside this download. It also holds the bots' results (RESULTS.md) and the single
changes that make Princess Fixed (princess-fixes).
