"""Exercise the CLI and bootstrap against an origin that serves real TLS."""
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import socket
import ssl
import threading

from publish_test import *

PARTS = (("javascript", "bin/bun"), ("browser", "session/web/helper.mjs"))


def tls_material(root):
    key, cert = root / "tls-key.pem", root / "tls-cert.pem"
    if not key.exists():
        passed(command(
            "openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1",
            "-nodes", "-keyout", key, "-out", cert, "-days", "1", "-subj", "/CN=fixture",
            "-addext", "subjectAltName=IP:127.0.0.1",
        ))
    return key, cert


def normal(handler, content):
    reply(handler, 200, len(content), content)


def without_length(handler, content):
    reply(handler, 200, None, content + b"x")


def reply(handler, status, size, body, **headers):
    handler.send_response(status)
    if size is not None:
        handler.send_header("Content-Length", str(size))
    for name, value in headers.items():
        handler.send_header(name, value)
    handler.end_headers()
    if body:
        try:
            handler.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError, ssl.SSLEOFError):
            pass  # A refusal can close before the server finishes its body.


class Objects(BaseHTTPRequestHandler):
    def do_GET(self):
        self.server.requests.append(self.path)
        prefix = "/stream/"
        if not self.path.startswith(prefix):
            reply(self, 404, 0, b"")
            return
        relative = self.path.removeprefix(prefix)
        origin = self.server.origin
        if ".." in relative.split("/") or relative.startswith("/") or not (origin / relative).is_file():
            reply(self, 404, 0, b"")
            return
        content = (origin / relative).read_bytes()
        self.server.responses.append(len(content))
        self.server.overrides.get(relative, self.server.response)(self, content)

    def log_message(self, *args):
        pass


@contextmanager
def hosted(s, tls=True):
    server = ThreadingHTTPServer(("127.0.0.1", 0), Objects)
    server.origin = s.origin
    server.requests, server.responses, server.overrides = [], [], {}
    server.response = normal
    address = f"127.0.0.1:{server.server_port}/stream"
    server.url = f"http://{address}"
    if tls:
        key, cert = tls_material(s.signer.parent)
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(cert, key)
        server.socket = context.wrap_socket(server.socket, server_side=True)
        server.url = f"https://{address}"
        s.env["CURL_CA_BUNDLE"] = str(cert)
    s.env["EXACT_TOOLCHAIN_ORIGIN"] = server.url
    thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.02})
    thread.start()
    try:
        yield server
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


def bootstrap(s, url, *args):
    return command(BINS / "exact-bootstrap", s.app, url, s.cache, "--", *args, env=s.env)


class HttpsOrigin(unittest.TestCase):
    def test_https_checks_and_applies_with_shared_verifier(self):
        for names in ((), PARTS[:1], PARTS[1:], PARTS):
            for size in (128, 8192):
                with self.subTest(parts=len(names), bytes=size), tempfile.TemporaryDirectory() as folder:
                    root = Path(folder)
                    s = Slice(root, update_schema())
                    first = s.build(FIRST, size, names)
                    second = s.build(SECOND, size, names)
                    s.qualify(FIRST, True)
                    s.qualify(SECOND, True)
                    passed(s.publish(FIRST))
                    passed(s.publish(SECOND))
                    initial = {"toolchain": f"sha256:{first['hash']}"}
                    write(s.app_file, initial)
                    record = f"commits/{SECOND}.json"
                    blobs = [f"{r['hash']}.tar.gz" for r in (second, *(second["parts"][name] for name in sorted(second["parts"])))]
                    with hosted(s) as server:
                        # Cold bootstrap can fetch its old pin while the stream advertises a newer one.
                        assert "pinned fixture ran" in passed(bootstrap(s, server.url, "run"))
                        assert server.requests == [f"/stream/{first['hash']}.tar.gz"]
                        server.requests.clear()
                        assert "pinned fixture ran" in passed(bootstrap(s, server.url, "run"))
                        assert server.requests == []
                        before = snapshot(s.app), snapshot(s.cache)
                        start = time.monotonic()
                        check = s.update("--check")
                        checked = update_result(check, s.schema)
                        assert checked["status"] == "available" and checked["sequence"] == 2, checked
                        assert server.requests == ["/stream/head.json"], server.requests
                        assert server.responses[-1] <= 512
                        s.reads(check, {"head": [s.head.stat().st_size]})
                        assert before == (snapshot(s.app), snapshot(s.cache))
                        elapsed = (time.monotonic() - start) * 1000
                        print(f"HTTPS check at {size} payload bytes and {len(names)} parts: 1 request, {server.responses[-1]} bytes, {elapsed:.1f} ms")

                        expected = [f"/stream/{p}" for p in ("head.json", record, *blobs)]
                        server.requests.clear()
                        start = time.monotonic()
                        applied = s.update()
                        assert update_result(applied, s.schema)["status"] == "updated"
                        assert server.requests == expected, server.requests
                        s.reads(applied, {"head": [s.head.stat().st_size],
                                          "record": [(s.origin / record).stat().st_size],
                                          "archive": [(s.origin / p).stat().st_size for p in blobs]})
                        elapsed = (time.monotonic() - start) * 1000
                        print(f"HTTPS apply at {size} payload bytes and {len(names)} parts: {len(expected)} requests, {sum(server.responses[-len(expected):])} bytes, {elapsed:.1f} ms")
                        cli_pin, cli_cache = s.app_file.read_bytes(), snapshot(s.cache)
                        write(s.app_file, initial)
                        shutil.rmtree(s.cache)
                        assert "pinned fixture ran" in passed(bootstrap(s, server.url, "run"))
                        server.requests.clear()
                        assert "Updated toolchain" in passed(bootstrap(s, server.url, "update"))
                        assert server.requests == expected, server.requests
                        # Markers include filesystem identities, so compare the archive and
                        # installed files themselves across the two clients.
                        payloads = lambda entries: {name: value for name, value in entries.items()
                                                    if not name.endswith("/.complete.json")}
                        assert cli_pin == s.app_file.read_bytes()
                        assert payloads(cli_cache) == payloads(snapshot(s.cache))

    def test_transport_refusals_leave_cache_unchanged(self):
        with tempfile.TemporaryDirectory() as folder:
            s, packs = fresh(folder, names=PARTS)
            passed(s.publish(FIRST))
            passed(s.update())
            passed(s.publish(SECOND))
            keep = lambda: (snapshot(s.app), snapshot(s.cache), snapshot(s.origin))
            before = keep()
            last = f"{packs[SECOND]['parts']['javascript']['hash']}.tar.gz"
            with hosted(s) as server, hosted(s) as other:
                with socket.socket() as port:
                    port.bind(("127.0.0.1", 0))
                    location = f"https://127.0.0.1:{port.getsockname()[1]}/stream"
                    s.env["EXACT_TOOLCHAIN_ORIGIN"] = location
                    refused(s.update(), "toolchain.origin-connection")
                    refused(bootstrap(s, location, "update"), "toolchain.origin-connection")
                    assert keep() == before
                    s.env["EXACT_TOOLCHAIN_ORIGIN"] = server.url
                faults = (
                    ("head.json", lambda h, b: normal(h, b.ljust(513)), "toolchain.head-invalid"),
                    ("head.json", lambda h, b: normal(h, b.replace(SECOND.encode(), FIRST.encode())),
                     "toolchain.head-signature"),
                    (f"commits/{SECOND}.json", lambda h, b: normal(h, b + b"x"), "toolchain.hash-mismatch"),
                    ("head.json", lambda h, b: reply(h, 302, 0, b"", Location=other.url + "/head.json"),
                     "toolchain.origin-redirect"),
                    (last, lambda h, b: reply(h, 200, len(b), b[:-1]), "toolchain.origin-truncated"),
                    (last, lambda h, b: normal(h, b + b"x"), "toolchain.archive-size"),
                    (last, without_length, "toolchain.archive-size"),
                    (last, lambda h, b: normal(h, bytes([b[0] ^ 1]) + b[1:]), "toolchain.hash-mismatch"),
                )
                for path, respond, code in faults:
                    with self.subTest(code=code):
                        server.overrides = {path: respond}
                        for run in (s.update, lambda: bootstrap(s, server.url, "update")):
                            server.requests.clear()
                            result = run()
                            if code == "toolchain.origin-redirect":
                                assert other.requests == [], "the downloader followed a redirect to another origin"
                            refused(result, code)
                            assert server.requests[-1:] == [f"/stream/{path}"] and keep() == before
                # A failed cold launch leaves even an absent cache absent.
                pinned = f"{packs[FIRST]['hash']}.tar.gz"
                server.overrides = {pinned: lambda h, b: normal(h, bytes([b[0] ^ 1]) + b[1:])}
                cold = s.cache.with_name("cold-cache")
                refused(command(BINS / "exact-bootstrap", s.app, server.url, cold, "--", "run", env=s.env),
                        "toolchain.hash-mismatch")
                assert not cold.exists() and keep() == before
                server.overrides = {}
                bad_tls = dict(s.env)
                bad_tls.pop("CURL_CA_BUNDLE")
                refused(command(BINS / "exact", "update", "--json", cwd=s.app, env=bad_tls),
                        "toolchain.origin-tls")
                assert keep() == before
                no_curl = dict(s.env, PATH="")
                refused(command(BINS / "exact", "update", "--json", cwd=s.app, env=no_curl),
                        "toolchain.origin-downloader")
                assert keep() == before
                assert update_result(s.update(), s.schema)["status"] == "updated"

    def test_timeout_is_for_the_whole_read(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder)
            passed(s.publish(FIRST))
            before = snapshot(s.app), snapshot(s.cache)
            with hosted(s) as server:
                s.env["EXACT_TOOLCHAIN_FETCH_TIMEOUT_MS"] = "700"

                def delay(handler, content):
                    time.sleep(0.3)
                    normal(handler, content)

                server.response = delay
                result = s.update()
                assert result.returncode != 0, "each fetch reset the origin deadline"
                refused(result, "toolchain.origin-timeout")
                assert server.requests[:2] == ["/stream/head.json", f"/stream/commits/{FIRST}.json"]
                assert before == (snapshot(s.app), snapshot(s.cache))


    def test_only_development_loopback_can_use_http(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder)
            passed(s.publish(FIRST))
            with hosted(s, tls=False) as server:
                s.env.pop("EXACT_TOOLCHAIN_TEST_LOOPBACK_HTTP", None)
                if COUNTS:
                    assert update_result(s.update("--check"), s.schema)["status"] == "available"
                else:
                    refused(s.update("--check"), "toolchain.origin-invalid")
                    assert server.requests == []
                s.env["EXACT_TOOLCHAIN_TEST_LOOPBACK_HTTP"] = "1"
                assert update_result(s.update("--check"), s.schema)["status"] == "available"
                s.env["EXACT_TOOLCHAIN_ORIGIN"] = server.url.replace("127.0.0.1", "localhost")
                refused(s.update("--check"), "toolchain.origin-invalid")
                s.env["EXACT_TOOLCHAIN_ORIGIN"] = ""
                refused(s.update("--check"), "toolchain.offline")
