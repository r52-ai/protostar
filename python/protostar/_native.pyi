import os
from collections.abc import Sequence

__version__: str

class Link:
    @staticmethod
    def own(
        node_paths: Sequence[str | os.PathLike[str]],
        recipe_paths: Sequence[str | os.PathLike[str]],
        device: str,
        lessons: str | os.PathLike[str] | None = None,
        allow_lessons: bool = False,
    ) -> Link: ...
    @staticmethod
    def app(control: str | os.PathLike[str] | None) -> Link: ...
    def send(self, request: str) -> str: ...
    def close(self) -> None: ...

def schema() -> str: ...
