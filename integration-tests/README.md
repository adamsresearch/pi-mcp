# Integration Tests

End-to-end hardware tests that bootload `echo.img` onto a real Pi through a running remote-pi server, verify serial echo through the SDK, power-cycle, and repeat. Both the Rust and Python SDK clients are exercised. Tests skip automatically when the environment variables are not set.

```sh
# Rust SDK
cd integration-tests/rust
REMOTE_PI_TEST_URL=http://localhost:3000 \
REMOTE_PI_TEST_KEY=rp_... \
REMOTE_PI_TEST_DEVICE_ID=1 \
  cargo test -- --nocapture

# Python SDK
cd integration-tests/python
REMOTE_PI_TEST_URL=http://localhost:3000 \
REMOTE_PI_TEST_KEY=rp_... \
REMOTE_PI_TEST_DEVICE_ID=1 \
  uv run pytest -v
```
