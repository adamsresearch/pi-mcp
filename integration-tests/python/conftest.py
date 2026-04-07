"""Pytest fixtures for hardware integration tests.

Reads connection info from environment variables. Skips if not set.
"""

from __future__ import annotations

import os

import pytest


@pytest.fixture(scope="session")
def server():
    url = os.environ.get("REMOTE_PI_TEST_URL")
    key = os.environ.get("REMOTE_PI_TEST_KEY")
    device_id = os.environ.get("REMOTE_PI_TEST_DEVICE_ID")
    if not (url and key and device_id):
        pytest.skip(
            "set REMOTE_PI_TEST_URL, REMOTE_PI_TEST_KEY, "
            "and REMOTE_PI_TEST_DEVICE_ID to run hardware tests"
        )

    return {
        "base_url": url.rstrip("/"),
        "api_key": key,
        "device_id": int(device_id),
    }
