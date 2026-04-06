from __future__ import annotations

import json
from typing import Any, Optional
from urllib.parse import urlencode, urlparse, urlunparse

import requests
import websocket

from .models import ApiKey, CreatedApiKey, Device, Reservation


class RemotePiError(RuntimeError):
    pass


class UartStream:
    def __init__(self, ws: websocket.WebSocket) -> None:
        self._ws = ws

    def read(self) -> bytes:
        while True:
            data = self._ws.recv()
            if isinstance(data, bytes):
                return data
            try:
                msg = json.loads(data)
            except (json.JSONDecodeError, TypeError):
                continue
            if msg.get("type") == "status":
                continue
            if msg.get("type") == "error":
                raise RemotePiError(msg.get("message", data))

    def write(self, data: bytes) -> None:
        self._ws.send_binary(data)

    def send_control(self, message: dict) -> None:
        """Send a JSON control message to the server via a text frame."""
        self._ws.send(json.dumps(message))

    def close(self) -> None:
        self._ws.close()


class RemotePiClient:
    def __init__(self, base_url: str, api_key: str) -> None:
        self.base_url = base_url.rstrip("/")
        self.api_key = api_key
        self.session = requests.Session()
        self.session.headers.update({"Authorization": f"Bearer {api_key}"})

    def list_devices(self, tags: Optional[dict[str, str]] = None) -> list[Device]:
        params: dict[str, str] = {}
        if tags:
            params.update({f"tag.{key}": value for key, value in tags.items()})
        data = self._request("GET", "/api/devices", params=params)
        return [Device(**item) for item in data]

    def reserve(
        self,
        device_id: Optional[int] = None,
        tags: Optional[dict[str, str]] = None,
    ) -> Reservation:
        data = self._request("POST", "/api/reserve", json={"device_id": device_id, "tags": tags})
        return Reservation(**data)

    def release(self, device_id: int) -> None:
        self._request("POST", f"/api/release/{device_id}")

    def reservations(self) -> list[Reservation]:
        data = self._request("GET", "/api/reservations")
        return [Reservation(**item) for item in data]

    def power(self, device_id: int, action: str) -> None:
        self._request("POST", f"/api/devices/{device_id}/power", json={"action": action})

    def connect(self, device_id: int) -> UartStream:
        ws_url = _websocket_url(
            self.base_url, f"/api/devices/{device_id}/connect", {"token": self.api_key}
        )
        ws = websocket.create_connection(ws_url)
        return UartStream(ws)

    def list_api_keys(self) -> list[ApiKey]:
        data = self._request("GET", "/api/keys")
        return [ApiKey(**item) for item in data]

    def create_api_key(self, name: str) -> CreatedApiKey:
        data = self._request("POST", "/api/keys", json={"name": name})
        return CreatedApiKey(**data)

    def revoke_api_key(self, key_id: int) -> None:
        self._request("DELETE", f"/api/keys/{key_id}")

    def _request(self, method: str, path: str, **kwargs: Any) -> Any:
        response = self.session.request(method, f"{self.base_url}{path}", timeout=10, **kwargs)
        if response.status_code >= 400:
            try:
                payload = response.json()
            except ValueError:
                payload = {"error": response.text}
            raise RemotePiError(payload.get("error", response.text))
        if response.content:
            return response.json()
        return None


def _websocket_url(base_url: str, path: str, query: dict[str, str]) -> str:
    parsed = urlparse(base_url)
    scheme = "wss" if parsed.scheme == "https" else "ws"
    return urlunparse(
        (
            scheme,
            parsed.netloc,
            path,
            "",
            urlencode(query),
            "",
        )
    )
