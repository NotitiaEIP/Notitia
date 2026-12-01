"""Minimal client for the big models of training: DeepInfra with the team's key, or the app's gateway (both speak
the OpenAI API)."""

import json
import re
import threading
import time
import urllib.error
import urllib.request

from .config import api_settings

THINK = re.compile(r"<think>.*?</think>", re.S)
THROTTLE_SECONDS = 20
# Ten waits of 20 s cover three windows of a minute, even with several workers sharing the key.
THROTTLE_WAITS = 10


class GatewayError(RuntimeError):
    pass


class Gateway:
    def __init__(self):
        settings = api_settings()
        if not settings["url"] or not settings["key"]:
            raise GatewayError("Aucune clé : renseigne AI_API_KEY_TRAINING (DeepInfra), ou AI_BASE_URL et AI_API_KEY, "
                               "dans .env")
        self.name = settings["name"]
        self.base_url = settings["url"].rstrip("/")
        self._key = settings["key"]
        self._models = settings["models"]
        self._lock = threading.Lock()
        self.cost = 0.0

    def _request(self, path, payload=None, timeout=60):
        request = urllib.request.Request(
            self.base_url + path,
            data=json.dumps(payload).encode("utf-8") if payload is not None else None,
            headers={"Authorization": f"Bearer {self._key}", "Content-Type": "application/json"},
        )
        with urllib.request.urlopen(request, timeout=timeout) as response:
            cost = response.headers.get("x-litellm-response-cost")
            if cost:
                with self._lock:
                    self.cost += float(cost)
            return json.loads(response.read().decode("utf-8"))

    def models(self):
        """The models this key may call, under the provider's names and under the kit's."""
        try:
            found = [m["id"] for m in self._request("/models")["data"]]
        except urllib.error.HTTPError as e:
            raise GatewayError(f"HTTP {e.code} sur /models (clé refusée ?)") from e
        except (urllib.error.URLError, TimeoutError, ConnectionError) as e:
            raise GatewayError(f"{self.name} injoignable : {e}") from e
        return found + [name for name, model in self._models.items() if model in found]

    def chat(self, model, messages, temperature=0.7, max_tokens=4000, retries=4):
        payload = {"model": self._models.get(model, model), "messages": messages, "temperature": temperature,
                   "max_tokens": max_tokens}
        attempt = throttled = 0
        while True:
            try:
                data = self._request("/chat/completions", payload, timeout=300)
                # DeepInfra tells the cost in the answer, the gateway in a header (counted by _request).
                spent = (data.get("usage") or {}).get("estimated_cost")
                if spent:
                    with self._lock:
                        self.cost += float(spent)
                return THINK.sub("", data["choices"][0]["message"]["content"] or "").strip()
            except urllib.error.HTTPError as e:
                body = e.read()[:300].decode("utf-8", errors="replace")
                # Too many calls this minute: the key's limit counts per minute, so waiting is enough.
                if e.code == 429 and throttled < THROTTLE_WAITS:
                    throttled += 1
                    time.sleep(THROTTLE_SECONDS)
                    continue
                # Budget exhausted or bad key: retrying only burns time.
                if e.code in (400, 401, 403, 429) or attempt == retries - 1:
                    raise GatewayError(f"HTTP {e.code} : {body}") from e
            except (urllib.error.URLError, TimeoutError, ConnectionError) as e:
                if attempt == retries - 1:
                    raise GatewayError(f"{self.name} injoignable : {e}") from e
            time.sleep(2 * 2 ** attempt)
            attempt += 1
