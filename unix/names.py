"""The product's names. They come from product.py: beside the Windows kit in the repository, beside this file in the
source archive."""

import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
SOURCE_ARCHIVE = (HERE.parent / "inputs.json").is_file()
KIT_TOOLS = HERE.parent / "windows/unified_lobby"
sys.path.append(str(HERE if SOURCE_ARCHIVE else KIT_TOOLS))
import product  # noqa: E402

ARCHIVE_ROOT = product.ARCHIVE_ROOT
ARCHIVE = f"{ARCHIVE_ROOT}-Unix.tar.gz"
JAR = product.JAR
LINUX_NAME = product.FILE_NAME.lower()  # folder and menu entry on Linux

if not re.fullmatch(r"[\w .()&+-]+", product.NAME) or not re.fullmatch(r"[A-Za-z0-9._-]+", product.FILE_NAME):
    raise ValueError("product.py: a name has characters that the shell scripts cannot hold")


def fill(text: str) -> str:
    title = f"{product.NAME} {product.VERSION} for macOS and Linux"
    text = text.replace("@TITLE@", f"{title}\n{'=' * len(title)}")
    return product.fill(text.replace("@LINUX_NAME@", LINUX_NAME).replace("@ARCHIVE_ROOT@", ARCHIVE_ROOT))
