# SPDX-License-Identifier: MIT OR Apache-2.0
"""The hand-written half of the client: opening comps, sending requests,
errors, and edits that are one undo step."""

from __future__ import annotations

import json
import os
import warnings
from collections.abc import Iterator, Mapping, Sequence
from contextlib import contextmanager
from typing import Any

from ._api import Requests
from ._native import Link

Path = str | os.PathLike[str]


class Error(Exception):
    """A request ProtoStar refused.

    ``code`` is one of the command API's error codes, such as
    ``unknown_node``; ``hint`` says what to do about it, and ``details`` is
    the whole error as it came.
    """

    def __init__(self, details: Mapping[str, Any]) -> None:
        self.details = dict(details)
        self.code: str = self.details.get("code", "")
        self.message: str = self.details.get("message", "")
        self.hint: str | None = self.details.get("hint")
        text = f"{self.code}: {self.message}"
        super().__init__(f"{text} {self.hint}" if self.hint else text)

    def __reduce__(self) -> tuple[Any, ...]:
        return (type(self), (self.details,))


class ProtoStarWarning(UserWarning):
    """Something a request did that is worth knowing."""


class Comp(Requests):
    """One open comp. Get one from ``open``, ``new`` or ``attach``."""

    def __init__(self, link: Link, *, attached: bool) -> None:
        self._link = link
        self._changeset: str | None = None
        #: Whether this is the comp open in the app.
        self.attached = attached
        #: The comp's revision after the last request.
        self.rev: int | None = None
        super().__init__(self.request)

    def request(self, cmd: str, args: Mapping[str, Any] | None = None) -> Any:
        """Sends the request ``cmd``, such as ``"node.add"``, and returns its
        result. The methods all come here."""
        message = {**(args or {}), "cmd": cmd}
        if self._changeset is not None and cmd in self._staged:
            message.setdefault("changeset", self._changeset)
        out = json.loads(self._link.send(json.dumps(message, default=_plain)))
        for w in out.get("warnings") or ():
            text = w if isinstance(w, str) else w.get("message", json.dumps(w))
            warnings.warn(text, ProtoStarWarning, stacklevel=3)
        if not out.get("ok"):
            raise Error(out.get("error") or {"message": "no reason given"})
        self.rev = out.get("rev", self.rev)
        return out.get("result")

    @contextmanager
    def edit(self, label: str) -> Iterator[Comp]:
        """Makes everything in the ``with`` block one undo step called
        ``label``. If the block raises, none of it happens::

            with comp.edit("Warm the key light"):
                comp.param.set(node=a, param="gain", value=1.2)
                comp.param.set(node=b, param="gain", value=1.1)

        Commands and queries in the block work on a staged copy. Files are
        written from the comp as it was, so save and render after the block.
        """
        if self._changeset is not None:
            raise ValueError("comp.edit can't go inside another")
        staged = self.request("changeset.begin", {"label": label})["changeset"]
        self._changeset = staged
        try:
            yield self
        except BaseException:
            self._changeset = None
            self.request("changeset.reject", {"changeset": staged})
            raise
        self._changeset = None
        try:
            self.request("changeset.accept", {"changeset": staged})
        except Error:
            self.request("changeset.reject", {"changeset": staged})
            raise

    def close(self) -> None:
        """Lets go of the comp, once its render jobs have finished. It
        doesn't save: use ``comp.session.save()``. Edits to a comp that has
        a file are kept in its journal, and are there when it is opened
        again."""
        self._link.close()

    def __enter__(self) -> Comp:
        return self

    def __exit__(self, *_: object) -> None:
        self.close()


def _plain(value: Any) -> Any:
    """What ``json`` can't write itself: paths, and arrays such as NumPy's."""
    if isinstance(value, os.PathLike):
        return os.fspath(value)
    if hasattr(value, "tolist"):
        return value.tolist()
    if hasattr(value, "__iter__"):
        return list(value)
    raise TypeError(f"{type(value).__name__} can't be sent to ProtoStar")


def new(
    path: Path | None = None,
    *,
    device: str = "auto",
    node_paths: Sequence[Path] = (),
    recipe_paths: Sequence[Path] = (),
    lesson_path: Path | None = None,
    allow_lessons: bool = False,
) -> Comp:
    """A new, empty comp in this process. With a ``path`` it is saved there
    by ``comp.session.save()``. ``device`` says where renders run: ``auto``,
    ``cpu`` or ``gpu``. ``allow_lessons`` lets the script read lesson files
    and change the lesson library, which is this user's own unless
    ``lesson_path`` names another folder."""
    link = Link.own(list(node_paths), list(recipe_paths), device, lesson_path, allow_lessons)
    comp = Comp(link, attached=False)
    if path is not None:
        comp.request("session.new", {"path": os.path.abspath(path)})
    return comp


def open(
    path: Path,
    *,
    device: str = "auto",
    node_paths: Sequence[Path] = (),
    recipe_paths: Sequence[Path] = (),
    lesson_path: Path | None = None,
    allow_lessons: bool = False,
) -> Comp:
    """Opens the comp at ``path`` in this process, without the app. If the
    app has it open, use :func:`attach` instead: two sessions on one file
    overwrite each other. ``lesson_path`` and ``allow_lessons`` are as for
    :func:`new`."""
    link = Link.own(list(node_paths), list(recipe_paths), device, lesson_path, allow_lessons)
    comp = Comp(link, attached=False)
    comp.request("session.open", {"path": os.path.abspath(path)})
    return comp


def attach(control: Path | None = None) -> Comp:
    """The comp open in the running app. Edits land at once, each an undo
    step under "Script"; the first one that writes a file asks the artist.
    Raises ``ConnectionError`` when the app isn't running. ``control`` names
    the app's control file, when it isn't the usual one."""
    return Comp(Link.app(control), attached=True)
