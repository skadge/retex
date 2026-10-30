from os import PathLike
from typing import Mapping, Optional, Union

__version__: str

class RetexError(Exception):
    diagnostics: list[Diagnostic]
    log: str

class Diagnostic:
    severity: str
    message: str
    origin: Optional[str]
    file: Optional[str]
    line: Optional[int]
    column: Optional[int]
    source: Optional[str]
    notes: list[str]
    help: list[str]

class Document:
    pages: int
    passes: int
    seconds: float
    log: str
    diagnostics: list[Diagnostic]
    errors: list[Diagnostic]
    warnings: list[Diagnostic]
    def to_pdf(self) -> bytes: ...
    def to_svg(self) -> str: ...
    def to_odt(self) -> bytes: ...
    def to_odp(self) -> bytes: ...
    def to_html(self) -> str: ...
    def to_markdown(self, media: str = "media") -> str: ...
    def markdown(self, media: str = "media") -> tuple[str, dict[str, bytes]]: ...
    def save(self, path: Union[str, PathLike[str]]) -> None: ...

class Retex:
    def __init__(
        self,
        *,
        passes: Optional[int] = None,
        shell_escape: bool = False,
        accessible: bool = False,
        working_dir: Union[str, PathLike[str], None] = None,
        job_name: Optional[str] = None,
        files: Optional[Mapping[str, Union[str, bytes]]] = None,
        keep_files: Union[str, PathLike[str], None] = None,
    ) -> None: ...
    def __call__(self, source: str) -> Document: ...
    def compile(self, source: str) -> Document: ...
    def compile_file(self, path: Union[str, PathLike[str]]) -> Document: ...
