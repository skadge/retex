from os import PathLike
from typing import Any, Literal, Mapping, Optional, Union, overload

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
    category: Optional[str]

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
    def to_docx(self) -> bytes: ...
    def to_pptx(self) -> bytes: ...
    def to_html(
        self,
        *,
        layout: Optional[Literal["simple", "accurate"]] = None,
        css: Optional[str] = None,
        page_references: Optional[Literal["keep", "replace"]] = None,
    ) -> str: ...
    def to_epub(
        self,
        *,
        layout: Optional[Literal["simple", "accurate"]] = None,
        css: Optional[str] = None,
        page_references: Optional[Literal["keep", "replace"]] = None,
    ) -> bytes: ...
    def to_markdown(self, media: str = "media") -> str: ...
    def markdown(self, media: str = "media") -> tuple[str, dict[str, bytes]]: ...
    def save(self, path: Union[str, PathLike[str]]) -> None: ...
    @overload
    def to_png(self, page: int = 0, dpi: float = 150, alpha: bool = False, crop: bool = False) -> bytes: ...
    @overload
    def to_png(self, page: None, dpi: float = 150, alpha: bool = False, crop: bool = False) -> list[bytes]: ...
    # numpy.ndarray of uint8, (height, width, 3) or (height, width, 4); a
    # list of them for page=None.
    def to_numpy(self, page: Optional[int] = 0, dpi: float = 150, alpha: bool = False, crop: bool = False) -> Any: ...
    # PIL.Image.Image; a list of them for page=None.
    def to_pil(self, page: Optional[int] = 0, dpi: float = 150, alpha: bool = False, crop: bool = False) -> Any: ...

class Retex:
    def __init__(
        self,
        *,
        passes: Optional[int] = None,
        shell_escape: Optional[bool] = None,
        accessible: bool = False,
        working_dir: Union[str, PathLike[str], None] = None,
        job_name: Optional[str] = None,
        files: Optional[Mapping[str, Union[str, bytes]]] = None,
        keep_files: Union[str, PathLike[str], None] = None,
        texlive: Optional[int] = None,
        downloads: Optional[str] = None,
        bundle: Union[str, PathLike[str], None] = None,
        shell: Optional[str] = None,
        texinputs: Optional[str] = None,
    ) -> None: ...
    def __call__(self, source: str) -> Document: ...
    def compile(self, source: str) -> Document: ...
    def compile_file(self, path: Union[str, PathLike[str]]) -> Document: ...
    def prepare(self) -> None: ...
