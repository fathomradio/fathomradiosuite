# SPDX-License-Identifier: GPL-2.0-or-later
"""A sample plugin: notes the dial, and puts a point on the map.

    python3 dial_note.py [--port 7311] [--seconds 60] [--place FN31 "Club station"]

It prints a line whenever the frequency or the mode changes. With --place it
shows a locator on the map of every connected app that has one. It cannot
tune, key or log: the station does not take that from a plugin.
"""

import argparse
import sys
import time

from fathom_plugin import Refused, Station


def main():
    asked = argparse.ArgumentParser()
    asked.add_argument("--port", type=int, default=7311)
    asked.add_argument("--seconds", type=float, default=60)
    asked.add_argument("--place", nargs=2, metavar=("LOCATOR", "LABEL"))
    asked = asked.parse_args()
    try:
        station = Station("dial-note", "0.1.0", asked.port)
    except Refused as e:
        print(e, file=sys.stderr)
        return 1
    print("station API %d.%d" % station.api, flush=True)
    if asked.place:
        locator, label = asked.place
        station.send({"type": "map_observation", "observation": {
            # The same id each time, so the map keeps one point.
            "event_id": f"dial-note-{locator}", "layer": "notes",
            "label": label, "source": "dial-note", "locator": locator,
            "utc_ms": int(time.time() * 1000),
        }})
    before = None
    end = time.monotonic() + asked.seconds
    try:
        while (left := end - time.monotonic()) > 0:
            event = station.next(left)
            if event is None:
                break
            if event["type"] == "rig_state":
                rig = event["snapshot"]
                now = (rig["freq_hz"], rig["mode"])
                if now != before:
                    print(f"{now[0] / 1e6:.6f} MHz {now[1]}", flush=True)
                    before = now
            elif event["type"] == "fault":
                print(event["text"], file=sys.stderr, flush=True)
    except KeyboardInterrupt:
        pass
    except OSError as e:
        print(e, file=sys.stderr)
        return 1
    station.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
