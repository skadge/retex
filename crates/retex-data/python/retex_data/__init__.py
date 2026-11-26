"""TeX Live packages for retex without a TeX Live installation.

The package holds the archive of retex's bundle ``core``, a set of TeX
Live packages of one year with their licences. The ``retex`` module
passes :func:`archive` to its builds when this package is installed
(``pip install retex[bundled]``); retex extracts the archive once into
its cache.
"""

from pathlib import Path

NAME = "core"
"""The bundle's name."""

YEAR = 2026
"""Its TeX Live year."""

FILE_NAME = f"retex-{NAME}-{YEAR}.tar.xz"
"""The archive's file name."""


def archive() -> str:
    """The path of the archive ``retex-core-YEAR.tar.xz``.

    Raises ``FileNotFoundError`` in a package made without it.
    """
    path = Path(__file__).with_name(FILE_NAME)
    if not path.is_file():
        raise FileNotFoundError(f"{path}: retex-data was packaged without its archive")
    return str(path)


def sha256() -> str:
    """The SHA-256 checksum of the archive, from its ``.sha256`` file."""
    text = Path(archive() + ".sha256").read_text(encoding="ascii")
    return text.split()[0]
