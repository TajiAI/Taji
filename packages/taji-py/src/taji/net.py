"""TCP streams through the plugin's proxy, for a library that ignores `HTTPS_PROXY`; and the relay's urls, for a
vendor's own client library of a `[sign_in]` plugin."""

import asyncio
import os
import urllib.parse


async def open_connection(host, port):
    """asyncio `(reader, writer)` to `host:port`, tunnelled by CONNECT through the plugin's proxy,
    which allows only its declared `net.hosts`. Without a proxy (an unsandboxed dev plugin) it
    connects directly. The proxy's refusal (403) raises `PermissionError` with its sentence, any
    other answer `ConnectionError`. TLS goes on top:
    `await writer.start_tls(ssl.create_default_context(), server_hostname=host)`."""
    proxy = os.environ.get("HTTPS_PROXY") or os.environ.get("https_proxy")
    if not proxy:
        return await asyncio.open_connection(host, port)
    u = urllib.parse.urlsplit(proxy)
    reader, writer = await asyncio.open_connection(u.hostname, u.port)
    target = f"[{host}]:{port}" if ":" in host and not host.startswith("[") else f"{host}:{port}"
    writer.write(f"CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n".encode())
    await writer.drain()
    head = (await reader.readuntil(b"\r\n\r\n")).decode("latin-1")
    status = head.split("\r\n", 1)[0]
    code = status.split(" ", 2)[1:2]
    if code != ["200"]:
        why = (await reader.read(4096)).decode(errors="replace").strip()
        writer.close()
        refused = PermissionError if code == ["403"] else ConnectionError
        raise refused(f"{target}: {why or status}")
    return reader, writer


def _relay():
    """The relay's `host:port`: its proxy's, as `HTTP_PROXY` names it inside the sandbox."""
    if not os.environ.get("TAJI_RELAY"):
        raise RuntimeError("TAJI_RELAY is not set: the relay serves a plugin with a [sign_in] only")
    return urllib.parse.urlsplit(os.environ["HTTP_PROXY"]).netloc


def relay_http(host):
    """`http://<the relay's host:port>/http/<host>`: a vendor's `host[:port]` as a REST library's base URL."""
    return f"http://{_relay()}/http/{host}"


def relay_ws(host, path):
    """`ws://<the relay's host:port>/ws/<host><path>`: a vendor's stream URL, `path` starting with `/`."""
    return f"ws://{_relay()}/ws/{host}{path}"
