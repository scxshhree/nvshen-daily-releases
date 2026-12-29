"""Bounded per-process GUI diagnostics, without credential values."""

from datetime import datetime
import logging
from logging.handlers import RotatingFileHandler
import os
from pathlib import Path
import re
import uuid


_SECRET_FIELD = re.compile(
    r"""(?ix)
    (\b(?:password|passwd|pwd|pw|token|access_token|refresh_token|
        authorization|secret|credential|sdk_code|session_key|logsign|
        sign|ticket)\b["']?\s*[:=]\s*)
    ("[^"]*"|'[^']*'|[^\s,;&}]+)
    """
)
_LONG_CODE = re.compile(r"""(?i)(\bcode["']?\s*[:=]\s*)["']?[\w-]{8,}["']?""")
_BEARER = re.compile(r"(?i)\bBearer\s+[A-Za-z0-9._~+/-]+=*")


def redact(text, secrets=()):
    text = str(text)
    for value in sorted({str(value) for value in secrets if value},
                        key=len, reverse=True):
        text = text.replace(value, "[redacted]")
    text = _BEARER.sub("Bearer [redacted]", text)
    text = _SECRET_FIELD.sub(lambda match: match[1] + "[redacted]", text)
    return _LONG_CODE.sub(lambda match: match[1] + "[redacted]", text)


class _QuietHandler(RotatingFileHandler):
    failed = False

    def handleError(self, record):
        self.failed = True


class SessionLog:
    def __init__(self, directory, max_bytes=2 * 1024 * 1024):
        directory = Path(directory)
        directory.mkdir(parents=True, exist_ok=True)
        stamp = datetime.now().strftime("%Y%m%d_%H%M%S")
        self.path = directory / (
            f"gui_{stamp}_{os.getpid()}_{uuid.uuid4().hex[:8]}.log")
        self.handler = _QuietHandler(self.path, maxBytes=max_bytes,
                                     backupCount=2, encoding="utf-8")
        self.handler.setFormatter(logging.Formatter("%(message)s"))
        self.closed = False

    def write(self, text):
        if self.closed:
            return False
        record = logging.LogRecord("nvshen.gui", logging.INFO, "", 0,
                                   redact(text), (), None)
        try:
            self.handler.handle(record)
            return not self.handler.failed
        except (OSError, ValueError):
            return False

    def close(self):
        if not self.closed:
            self.closed = True
            self.handler.close()
