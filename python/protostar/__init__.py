# SPDX-License-Identifier: MIT OR Apache-2.0
"""Drive ProtoStar from Python.

``open`` and ``new`` work on a comp in this process, without the app;
``attach`` works on the comp open in the app::

    import protostar

    with protostar.open("sh010_v003.comp") as comp:
        grade = comp.node.add(type="protostar.grade@1", name="Warm")
        comp.param.set(node=grade["id"], param="gain", value=[1.1, 1.0, 0.9, 1.0])
        comp.session.save()

Every request of the command API is a method, ``comp.<group>.<verb>``, that
takes keyword arguments and returns the request's result. A refused request
raises :class:`Error`.
"""

from ._client import Comp, Error, ProtoStarWarning, attach, new, open
from ._native import __version__

__all__ = ["Comp", "Error", "ProtoStarWarning", "attach", "new", "open", "__version__"]
