"""Exercise the local CW simulator and a separately built FathomLogger CLI."""
import argparse
import socket
import subprocess
from contextlib import contextmanager
from queue import Queue
from threading import Thread


@contextmanager
def process(*args):
    with subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True, encoding="utf-8") as child:
        output = Queue()

        def collect():
            for line in child.stdout:
                output.put(line.rstrip())
            output.put(None)

        def expect(fragment):
            line = output.get(timeout=10)
            if line is None or fragment not in line:
                raise RuntimeError(f"Expected {fragment!r}, received {line!r}")
            print(line)

        thread = Thread(target=collect, daemon=True)
        thread.start()
        try:
            yield child, expect
        finally:
            if child.poll() is None:
                child.terminate()
            child.wait(timeout=5)
            thread.join(timeout=2)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("simulator")
    parser.add_argument("logger")
    args = parser.parse_args()
    with process(args.simulator) as (server, expect_server):
        # Never connect to an existing service if the fixture failed to bind.
        expect_server("Simulation ready on 127.0.0.1:7300")

        def send(command):
            print(command, file=server.stdin, flush=True)

        with socket.create_connection(("127.0.0.1", 7300), timeout=5) as rig:
            with rig.makefile("rb") as stream:
                rig.sendall(b"K1AMXT-1\r\nSKIMMER/SETT\r\n")
                reply = b""
                for _ in range(32):
                    reply += stream.readline(2048)
                    if reply.count(b"Fathom >") == 2:
                        break
                if b"QTH=simulation" not in reply or server.poll() is not None:
                    raise RuntimeError("Missing simulated rig identity")
                rig.sendall(b"SKIMMER/QSY 7000.4\r\n")
                expect_server("Simulated dial 7000400 Hz")
                if not stream.readline().startswith(b"QSY 7000.400"):
                    raise RuntimeError("Missing simulated QSY confirmation")

        for attempt in range(2):
            with process(args.logger, "telnet", "K1AMXT", "--practice") as (client, expect):
                expect("Connected to FathomCW")
                if attempt == 0:
                    send("spot")
                expect("Spot W1AMXY 7000400 Hz CW")
                # The second login gets the spot again but never the previous click.
                send("spot")
                expect("(copies 2)")
                send("click")
                expect("Draft W1AMXY 7000400 Hz CW")
                expect("Practice contact verified in memory and discarded")
                if client.wait(timeout=5):
                    raise RuntimeError("Practice failed")
        send("quit")
        if server.wait(timeout=5):
            raise RuntimeError("Simulator failed")


if __name__ == "__main__":
    main()
