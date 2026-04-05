from __future__ import annotations

import os
import socket
import subprocess
import sys
import time
from pathlib import Path

import pytest
import requests


def _free_port() -> int:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


@pytest.fixture(scope="session")
def server() -> dict[str, str]:
    root = Path(__file__).resolve().parents[2]
    port = _free_port()
    env = os.environ.copy()
    env["REMOTE_PI_TEST_BIND"] = f"127.0.0.1:{port}"
    env["REMOTE_PI_TEST_ADMIN_PASSWORD"] = "admin"

    process = subprocess.Popen(
        ["cargo", "run", "-q", "-p", "remote-pi-web", "--bin", "test_server"],
        cwd=root,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )

    base_url = f"http://127.0.0.1:{port}"
    try:
        for _ in range(80):
            try:
                requests.get(f"{base_url}/", timeout=0.25)
                break
            except requests.RequestException:
                time.sleep(0.1)
        else:
            output = process.stdout.read() if process.stdout else ""
            raise RuntimeError(f"test server failed to start\n{output}")

        session = requests.Session()
        response = session.post(
            f"{base_url}/api/login",
            json={"username": "admin", "password": "admin"},
            timeout=5,
        )
        response.raise_for_status()
        api_key = session.post(f"{base_url}/api/keys", json={"name": "pytest"}, timeout=5).json()[
            "key"
        ]
        yield {"base_url": base_url, "api_key": api_key}
    finally:
        process.terminate()
        process.wait(timeout=10)
