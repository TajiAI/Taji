# SPDX-License-Identifier: Apache-2.0
"""A Python process plugin, `echo`'s twin, run by `python_gate.sh`. `pyecho/say {text}`
answers `{said}`, plus `packaging` (its version) when a lock carries it, and sets the node
`pyecho` to the last text."""

import os

import taji

try:
    import packaging
except ImportError:
    packaging = None

p = taji.plugin(os.path.join(os.path.dirname(os.path.abspath(__file__)), "taji-plugin.toml"))


@p.verb("pyecho/say")
def say(args, bindings):
    text = args.get("text")
    if not isinstance(text, str):
        raise taji.Refused(400, "bad_args", "`text` is a string")
    p.set("pyecho", {"text": text})
    said = {"said": text}
    if packaging is not None:
        said["packaging"] = packaging.__version__
    return said


if __name__ == "__main__":
    p.run()
