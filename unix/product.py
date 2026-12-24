"""The product's name and version. Everything the kit and the source archive call themselves comes from here."""
import re

NAME = "MMBot Arena"  # shown to players; also the install folder, the shortcut and the Game Log folder
FILE_NAME = "MMBot-Arena"  # in file names
VERSION = "0.1.2"
CONTACT = "nubattlevalue@gmail.com"

JAR = f"{FILE_NAME}-Bots.jar"
PLAY = f"Play-{FILE_NAME}.cmd"
INSTALL_CMD = f"Install-{FILE_NAME}.cmd"
INSTALL_PS1 = f"Install-{FILE_NAME}.ps1"
ARCHIVE_ROOT = f"{FILE_NAME}-{VERSION}"
ZIP = f"{ARCHIVE_ROOT}-Windows.zip"
SOURCE_ROOT = f"{ARCHIVE_ROOT}-Source"


def fill(text: str) -> str:
    """Put the names into a template."""
    for key, value in (("PRODUCT", NAME), ("FILE_NAME", FILE_NAME), ("VERSION", VERSION), ("CONTACT", CONTACT)):
        text = text.replace(f"@{key}@", value)
    return re.sub(r"(?m)^(.+)\n={5,}$", lambda m: m[1] + "\n" + "=" * len(m[1]), text)
