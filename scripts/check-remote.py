"""python3 scripts/check-remote.py BINARY [CHROME] — local TLS check, Python 3.11+ and openssl."""

import asyncio
import os
import secrets
import shutil
import socket
import ssl
import subprocess
import sys
import tempfile
from contextlib import asynccontextmanager
from pathlib import Path
from urllib.parse import urlsplit

LOOPBACK = "127.0.0.1"
QUERY, KEY, PROJECT = (secrets.token_hex(16) for _ in range(3))


def certificate(folder):
    def openssl(*args):
        subprocess.run(["openssl", *args], cwd=folder, check=True, stderr=subprocess.PIPE)

    (folder / "extensions").write_text(
        "basicConstraints=CA:FALSE\nsubjectAltName=DNS:localhost,IP:127.0.0.1\n"
    )
    for name in ("ca", "other-ca", "localhost"):
        openssl("req", "-new", "-nodes", "-newkey", "rsa:2048", "-keyout", name + ".key",
                "-subj", "/CN=" + name, "-out", name + ".pem",
                *(["-x509", "-days", "1"] if name != "localhost" else []))
    openssl("x509", "-req", "-in", "localhost.pem", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-set_serial", "2", "-days", "1", "-extfile", "extensions", "-out", "server.pem")
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain(folder / "server.pem", folder / "localhost.key")
    return tls


async def copy(reader, writer):
    while chunk := await reader.read(65536):
        writer.write(chunk)
        await writer.drain()


async def relay(reader, writer, chrome, seen):
    """Check both handshakes at the relay. Only the Chrome path and ordinary headers cross it."""
    try:
        request = (await reader.readuntil(b"\r\n\r\n")).decode("ascii").split("\r\n")
        target = urlsplit(request[0].split()[1])
        headers = {k.lower(): v for k, v in (line.split(": ", 1) for line in request[1:-2])}
        if (target.query != "token=" + QUERY or headers.get("authorization") != "Bearer " + KEY
                or headers.get("x-project") != PROJECT):
            writer.write(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n")
            return
        seen.append(target.path)
        if target.path == "/refused":
            writer.write(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
            return
        upstream, out = await asyncio.open_connection(LOOPBACK, chrome.port)
        try:
            headers["host"] = chrome.netloc
            for key in ("authorization", "x-project"):
                del headers[key]
            head = "".join(f"{key}: {value}\r\n" for key, value in headers.items())
            out.write(f"GET {target.path} HTTP/1.1\r\n{head}\r\n".encode())
            await out.drain()
            pipes = [asyncio.create_task(copy(reader, out)), asyncio.create_task(copy(upstream, writer))]
            _, pending = await asyncio.wait(pipes, return_when=asyncio.FIRST_COMPLETED)
            for task in pending:
                task.cancel()
            await asyncio.gather(*pipes, return_exceptions=True)
        finally:
            out.close()
    except ConnectionError:
        pass
    finally:
        writer.close()


def checked(text):
    if any(secret in text for secret in (KEY, PROJECT, QUERY)):
        raise AssertionError("a relay credential appeared in output")
    return text


@asynccontextmanager
async def serving(args, marker, env, folder):
    process = await asyncio.create_subprocess_exec(*args, cwd=folder, env=env, stderr=asyncio.subprocess.PIPE)
    try:
        async with asyncio.timeout(15):
            while line := await process.stderr.readline():
                line = checked(line.decode().strip())
                if marker in line:
                    endpoint = urlsplit(line.split(marker)[1])
                    break
            else:
                raise RuntimeError(f"{args[0]} exited before listening")
        yield endpoint
    finally:
        if process.returncode is None:
            process.terminate()
        try:
            await asyncio.wait_for(process.wait(), 10)
        except TimeoutError:
            process.kill()
            await process.wait()
        checked((await process.stderr.read()).decode())


async def exercise(binary, folder, endpoint, expected, seen, base, trust="ca.pem"):
    env = dict(base, BROWSER_CMD_CDP=endpoint + "?token=" + QUERY,
               BROWSER_CMD_CDP_HEADERS=f"Authorization: Bearer {KEY}; X-Project: {PROJECT}",
               SSL_CERT_FILE=str(folder / trust), BROWSER_CMD_RPC_TOKEN=secrets.token_hex(16),
               BROWSER_CMD_SESSION="remote-check", BROWSER_CMD_PROFILE=str(folder / "profile"),
               BROWSER_CMD_WORKSPACE=str(folder))
    seen.clear()
    async with serving([binary, "--serve", LOOPBACK + ":0"], "serving at ", env, folder) as daemon:
        env.update(BROWSER_CMD_ADDR=daemon.netloc, BROWSER_CMD_NO_SPAWN="1")

        async def run(*args, fails=False):
            process = await asyncio.create_subprocess_exec(binary, *args, cwd=folder, env=env,
                    stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.STDOUT)
            try:
                output, _ = await asyncio.wait_for(process.communicate(), 20)
            finally:
                if process.returncode is None:
                    process.kill()
                    await process.wait()
            output = checked(output.decode())
            if bool(process.returncode) != fails:
                raise AssertionError(output)
            return output

        assert "?…" in await run("doctor")
        if not expected:
            error = await run("eval", "1+2", fails=True)
            assert "certificate" in error.lower(), error
        elif expected == ["/refused"]:
            error = await run("eval", "1+2", fails=True)
            assert "403" in error and "?…" in error, error
        else:
            assert "relay-check" in await run("eval", "'relay-' + 'check'")
            error = await run("upload", "ref=@e1.1", "path=sample.txt", fails=True)
            assert "not available on a remote browser" in error, error
        assert seen == expected, seen
    traces = list((folder / ".browser-cmd/traces").glob("*.txt"))
    assert traces, "no error traces found"
    for trace in traces:
        checked(trace.read_text())
    print("ok", endpoint.split(":")[0], expected or "untrusted certificate refused")


async def main(folder):
    binary = Path(sys.argv[1]).resolve()
    chrome = sys.argv[2] if len(sys.argv) > 2 else (
        shutil.which("google-chrome") or "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
    env = dict(PATH=os.environ["PATH"], HOME=str(folder))
    # The trailing dot exercises the remote-host code path with a loopback-only DNS name.
    if any(addr[4][0] not in (LOOPBACK, "::1") for addr in socket.getaddrinfo("localhost.", 443)):
        raise RuntimeError("localhost. must resolve to loopback")
    launch = [chrome, "--headless", f"--user-data-dir={folder}/chrome", "--remote-debugging-port=0",
              "--no-first-run", "--no-default-browser-check", "--disable-background-networking",
              "--disable-sync", "--use-mock-keychain", "--password-store=basic", "about:blank"]
    async with serving(launch, "DevTools listening on ", env, folder) as address:
        seen = []
        server = await asyncio.start_server(lambda r, w: relay(r, w, address, seen), LOOPBACK, 0,
                                            ssl=certificate(folder))
        async with server:
            host = f"localhost.:{server.sockets[0].getsockname()[1]}"
            await exercise(binary, folder, "wss://" + host + address.path, [], seen, env, "other-ca.pem")
            await exercise(binary, folder, "wss://" + host + address.path, [address.path], seen, env)
            await exercise(binary, folder, "https://" + host, [], seen, env, "other-ca.pem")
            await exercise(binary, folder, "https://" + host, ["/json/version", address.path], seen, env)
            await exercise(binary, folder, "wss://" + host + "/refused", ["/refused"], seen, env)


if __name__ == "__main__":
    if not __debug__:
        sys.exit("Run this check with assertions enabled")
    with tempfile.TemporaryDirectory() as temp:
        asyncio.run(main(Path(temp)))
