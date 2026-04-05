from __future__ import annotations

from dataclasses import dataclass
from typing import Optional


@dataclass(slots=True)
class Device:
    id: int
    device_key: str
    usb_serial: Optional[str]
    name: Optional[str]
    created: str
    tags: dict[str, str]
    state: str
    manufacturer: Optional[str]
    product: Optional[str]
    tty_path: Optional[str]
    usb_path: Optional[str]


@dataclass(slots=True)
class Reservation:
    device_id: int
    device_name: Optional[str]
    user_id: int
    username: str


@dataclass(slots=True)
class ApiKey:
    id: int
    name: str
    created: str
    last_used: Optional[str]


@dataclass(slots=True)
class CreatedApiKey(ApiKey):
    key: str
