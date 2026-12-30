# SPDX-License-Identifier: GPL-2.0-or-later
"""The station API for a plugin, with nothing but Python's own library.

Copy this file next to your program. docs/plugins.md explains the rules.
"""

import json
import socket
import struct
import time

MAJOR, MINOR = 1, 23
MAX_FRAME = 256 * 1024
_HEADER = struct.Struct(">4sBBI")


class Refused(Exception):
    """There is no station, or it does not take this plugin. The text says why."""


class Station:
    """A connection to the station on this computer."""

    def __init__(self, name, version, port=7311):
        self.name = name
        self._held = b""
        try:
            self._socket = socket.create_connection(("127.0.0.1", port), 3)
        except OSError as e:
            raise Refused(f"no station on port {port}: {e}") from e
        try:
            self.send({
                "type": "hello", "peer": "plugin", "version": version,
                "client": name, "api": {"major": MAJOR, "minor": MINOR},
            })
            first = self.next(3)
        except OSError as e:
            first = {"type": "closed", "text": str(e)}
        kind = first and first["type"]
        if kind != "welcome":
            self._socket.close()
            if kind == "fault":
                raise Refused(first["text"])
            # A station before 1.23 does not know the name and hangs up.
            raise Refused("the station gave no welcome; plugins need station API 1.23")
        api = first.get("api") or {"major": 1, "minor": 0}
        self.api = (api["major"], api["minor"])
        if self.api[0] != MAJOR:
            self.close()
            raise Refused(f"the station speaks API {self.api[0]}.{self.api[1]}")

    def send(self, event):
        body = json.dumps(event).encode()
        if len(body) > MAX_FRAME:
            raise ValueError("the event is too long")
        self._socket.sendall(_HEADER.pack(b"FIPC", 1, 0, len(body)) + body)

    def next(self, seconds):
        """The next event, or None when none came in time.

        Skip a type you do not know: later versions add some.
        Raises OSError when the station has gone.
        """
        end = time.monotonic() + seconds
        while True:
            event = self._take()
            if event is not None:
                return event
            left = end - time.monotonic()
            if left <= 0:
                return None
            self._socket.settimeout(left)
            try:
                got = self._socket.recv(65536)
            except socket.timeout:
                return None
            if not got:
                raise ConnectionError("the station closed the connection")
            self._held += got

    def _take(self):
        if len(self._held) < _HEADER.size:
            return None
        magic, version, _, size = _HEADER.unpack_from(self._held)
        if magic != b"FIPC" or version != 1 or size > MAX_FRAME:
            raise ConnectionError("this is not a Fathom station")
        end = _HEADER.size + size
        if len(self._held) < end:
            return None
        body, self._held = self._held[_HEADER.size:end], self._held[end:]
        return json.loads(body)

    def close(self):
        try:
            self.send({"type": "bye", "client": self.name})
        except OSError:
            pass
        self._socket.close()
