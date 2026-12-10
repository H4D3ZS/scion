"""Minimal client for any OpenAI-compatible `/chat/completions` endpoint (llama.cpp, Lemonade,
vLLM, hosted APIs).

Configuration comes from the environment:

- `SCION_GEN_BASE_URL`  e.g. `http://127.0.0.1:8080/v1` (required)
- `SCION_GEN_MODEL`     model name sent in the request (required)
- `SCION_GEN_API_KEY`   bearer token (optional for local servers)
"""

from __future__ import annotations

import json
import os
import time
import urllib.error
import urllib.request
from dataclasses import dataclass


@dataclass
class Completion:
    content: str
    reasoning: str | None
    output_tokens: int
    tokens_estimated: bool


class ChatClient:
    def __init__(
        self,
        base_url: str,
        model: str,
        api_key: str | None = None,
        temperature: float = 0.2,
        max_tokens: int = 8192,
        timeout_s: float = 600.0,
        retries: int = 2,
    ) -> None:
        self.url = base_url.rstrip("/") + "/chat/completions"
        self.model = model
        self.api_key = api_key
        self.temperature = temperature
        self.max_tokens = max_tokens
        self.timeout_s = timeout_s
        self.retries = retries

    @classmethod
    def from_env(cls, **overrides) -> "ChatClient":
        base_url = os.environ.get("SCION_GEN_BASE_URL")
        model = os.environ.get("SCION_GEN_MODEL")
        if not base_url or not model:
            raise SystemExit("set SCION_GEN_BASE_URL and SCION_GEN_MODEL (and SCION_GEN_API_KEY if needed)")
        return cls(base_url, model, os.environ.get("SCION_GEN_API_KEY") or None, **overrides)

    def chat(self, messages: list[dict]) -> Completion:
        body = json.dumps(
            {
                "model": self.model,
                "messages": messages,
                "temperature": self.temperature,
                "max_tokens": self.max_tokens,
            }
        ).encode()
        headers = {"Content-Type": "application/json"}
        if self.api_key:
            headers["Authorization"] = f"Bearer {self.api_key}"
        last_error: Exception | None = None
        for attempt in range(self.retries + 1):
            request = urllib.request.Request(self.url, data=body, headers=headers, method="POST")
            try:
                with urllib.request.urlopen(request, timeout=self.timeout_s) as response:
                    payload = json.loads(response.read().decode())
                return parse_completion(payload)
            except (urllib.error.URLError, TimeoutError, json.JSONDecodeError) as error:
                last_error = error
                if attempt < self.retries:
                    time.sleep(2**attempt)
        raise RuntimeError(f"chat request to {self.url} failed: {last_error}")


def parse_completion(payload: dict) -> Completion:
    message = payload["choices"][0]["message"]
    content = message.get("content") or ""
    # llama.cpp / DeepSeek-style servers return thinking as `reasoning_content`, others `reasoning`.
    reasoning = message.get("reasoning_content") or message.get("reasoning") or None
    usage = payload.get("usage") or {}
    tokens = usage.get("completion_tokens")
    estimated = tokens is None
    if estimated:
        tokens = max(1, len(content + (reasoning or "")) // 4)
    return Completion(content, reasoning, int(tokens), estimated)
