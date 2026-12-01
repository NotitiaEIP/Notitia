"""Puts a trained module behind the address the app's test build calls, so the app's real screens use it today."""

import argparse
import json
import socket
import threading
import time
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from .config import gateway_settings, hub_settings, load_config
from .models import resolve

# What the module does not do goes on to the real gateway: the app's other screens keep working.
FORWARDED = ("/v1/embeddings", "/v1/audio/transcriptions")


def local_address():
    """This computer's address on the network a phone would reach it by."""
    try:
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
            probe.connect(("10.255.255.255", 1))
            return probe.getsockname()[0]
    except OSError:
        return "127.0.0.1"


def handler(loaded, label):
    lock = threading.Lock()
    gateway_url, gateway_key = gateway_settings()

    class Handler(BaseHTTPRequestHandler):
        # Product rule 1 of the app: no meeting text in a log. A line tells a path, a size and a time, nothing more.
        def log_message(self, *args):
            pass

        def send(self, status, data, kind="application/json"):
            self.send_response(status)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            if self.path.rstrip("/") == "/v1/models":
                return self.send(200, json.dumps({"data": [{"id": "notitia-smart", "object": "model"}]}).encode())
            self.send(404, b"{}")

        def do_POST(self):
            body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
            path = self.path.split("?")[0]
            if path in FORWARDED:
                return self.forward(path, body)
            if path != "/v1/chat/completions":
                return self.send(404, b"{}")
            try:
                request = json.loads(body)
                messages = {m["role"]: m["content"] for m in request["messages"]}
                system, user = messages.get("system", ""), messages["user"]
            except (ValueError, KeyError, TypeError):
                return self.send(400, b'{"error": "messages attendus : system et user"}')
            started = time.monotonic()
            # One reply at a time: two generations on the same weights would only slow each other down.
            with lock:
                reply = loaded.complete(system, user, min(int(request.get("max_tokens") or 1024), 1024))
            print(f"{path} : {len(user)} caractères lus, {len(reply)} écrits en {time.monotonic() - started:.0f} s", flush=True)
            self.send(200, json.dumps({"object": "chat.completion", "model": label, "choices": [
                {"index": 0, "finish_reason": "stop", "message": {"role": "assistant", "content": reply}}]}).encode("utf-8"))

        def forward(self, path, body):
            if not gateway_url or not gateway_key:
                return self.send(502, b'{"error": "passerelle non configuree"}')
            request = urllib.request.Request(gateway_url.rstrip("/") + path, data=body, headers={
                "Authorization": f"Bearer {gateway_key}", "Content-Type": self.headers.get("Content-Type", "application/json")})
            try:
                with urllib.request.urlopen(request, timeout=120) as response:
                    self.send(response.status, response.read(), response.headers.get("Content-Type", "application/json"))
            except urllib.error.HTTPError as e:
                self.send(e.code, e.read())
            except (urllib.error.URLError, TimeoutError):
                self.send(502, b'{"error": "passerelle injoignable"}')
            print(f"{path} : transmis à la passerelle", flush=True)

    return Handler


def main(argv):
    parser = argparse.ArgumentParser(prog="run serve", description=__doc__)
    parser.add_argument("--config", default="configs/prototype.toml")
    parser.add_argument("--model", default="run", metavar="MODELE", help="base, run, run:<nom> ou adapter:<dossier> (défaut : run)")
    parser.add_argument("--port", type=int, default=8767)
    parser.add_argument("--host", default="127.0.0.1",
                        help="0.0.0.0 pour qu'un téléphone du même Wi-Fi y accède : à réserver à un réseau de confiance")
    args = parser.parse_args(argv)

    model = resolve(args.model, load_config(args.config))
    if model["kind"] == "gateway":
        raise SystemExit("Ce modèle est déjà sur la passerelle : donne son adresse à l'app.")
    from .local import LocalModel
    loaded = LocalModel(model["base"], model.get("adapter"), hub_settings()[1])
    address = local_address() if args.host == "0.0.0.0" else args.host
    server = ThreadingHTTPServer((args.host, args.port), handler(loaded, model["label"]))
    print(f"{model['label']} répond sur http://{address}:{args.port}")
    print("Dans mobile/local.properties de l'app, puis relance le build de test :")
    print(f"  notitia.gateway.url=http://{address}:{args.port}")
    print("  notitia.gateway.key=atelier")
    # Android refuses plain HTTP unless the app's debug manifest allows it.
    print("Android refuse le HTTP en clair par défaut : passe par un tunnel HTTPS (cloudflared), ou autorise le clair "
          "dans le manifeste de debug de l'app.")
    if not loaded.on_gpu:
        print("Sans carte NVIDIA, un compte rendu met plus d'une minute : l'app, qui attend 60 s, abandonnera avant.")
    print("Ctrl+C pour arrêter.", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
