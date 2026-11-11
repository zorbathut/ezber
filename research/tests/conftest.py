import logging

import pytest


@pytest.fixture(autouse=True)
def fail_on_unexpected_log(request, caplog):
    """Any warning- or error-level log fails the test unless it is marked `expects_log`."""
    caplog.set_level(logging.DEBUG)
    yield
    if request.node.get_closest_marker("expects_log"):
        return
    bad = [r for r in caplog.get_records("call") if r.levelno >= logging.WARNING]
    assert not bad, f"unexpected log records: {[r.getMessage() for r in bad]}"


def pytest_configure(config):
    config.addinivalue_line("markers", "expects_log: the test deliberately triggers a warning or error log")
