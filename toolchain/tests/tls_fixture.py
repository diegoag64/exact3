"""TLS for a fixture bound to the IPv4 loopback address."""
import ssl
import subprocess

# Binding port zero allocates a different port, so the real downloader cannot connect here.
REFUSED_ORIGIN = "https://127.0.0.1:0"


def configure_tls(server, root):
    key, cert = root / "tls-key.pem", root / "tls-cert.pem"
    if not key.exists():
        subprocess.run([
            "openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1",
            "-nodes", "-keyout", key, "-out", cert, "-days", "1", "-subj", "/CN=fixture",
            "-addext", "subjectAltName=IP:127.0.0.1",
        ], capture_output=True, check=True, timeout=10)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(cert, key)
    server.socket = context.wrap_socket(server.socket, server_side=True)
    return cert
