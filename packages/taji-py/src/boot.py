"""How Taji starts Python: `[python, -I, -u, -B, <home>/sdk/boot.py, <script> | --worker]`.

`-I` keeps every `PYTHON*` variable, the user site and the working directory off
`sys.path`. This adds the SDK, then the environment `$TAJI_SITE` names (a site
directory, so its `.pth` files run), then the script's directory, points fd 1 at
stderr (the plugin's log) and fd 0 at the null device with the protocol on their duplicates, and runs the
script as `__main__`, or the worker of a compiled-in source."""

import os
import runpy
import site
import sys

sys.path.append(os.path.dirname(os.path.abspath(__file__)))
if os.environ.get("TAJI_SITE"):
    site.addsitedir(os.environ["TAJI_SITE"])

import taji  # noqa: E402

taji._claim_stdio()
if sys.argv[1:] == ["--worker"]:
    from taji import worker

    worker.main()
else:
    script = os.path.abspath(sys.argv[1])
    sys.path.append(os.path.dirname(script))
    sys.argv = sys.argv[1:]
    runpy.run_path(script, run_name="__main__")
