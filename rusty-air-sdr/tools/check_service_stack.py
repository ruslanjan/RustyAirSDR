# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
"""Offline smoke checks for the complete desktop bundle. Python 3.10+."""
from argparse import ArgumentParser
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from time import monotonic
import json
import os
import socket
import struct
import subprocess

FLAGS = getattr(subprocess, "CREATE_NO_WINDOW", 0)


def expect(condition, why):
    if not condition:
        raise RuntimeError(why)


def address(line):
    host, port = line.strip().rsplit(":", 1)
    expect(host == "127.0.0.1" and 0 < int(port) <= 65535, "bad service banner")
    return host, int(port)


def read_exact(sock, size):
    result = bytearray()
    while len(result) < size:
        chunk = sock.recv(size - len(result))
        expect(chunk, "unexpected service EOF")
        result.extend(chunk)
    return result


def rpc(addr, magic, payload):
    with socket.create_connection(addr, timeout=5) as sock:
        sock.sendall(struct.pack("<4sI", magic, len(payload)) + payload)
        actual, length = struct.unpack("<4sI", read_exact(sock, 8))
        expect(actual == magic and length <= 8 << 20, "invalid reply")
        reply = json.loads(read_exact(sock, length))
        expect("Ok" in reply, f"service refused the check: {reply}")
        return reply["Ok"]


def managed(binary, kind):
    """Simulate owner exit by closing the only parent end of the pipe."""
    with subprocess.Popen([binary, "0", "--managed"], creationflags=FLAGS,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
        with ThreadPoolExecutor(max_workers=1) as worker:
            try:
                line = worker.submit(child.stdout.readline, 64).result(timeout=10)
                addr = address(line.decode("ascii"))
                if kind == "reports":
                    result = rpc(addr, b"CSV1", b'T[["Traffic",["Name"],[["a,b"]]]]')
                    expect(result == 'Traffic\nName\n"a,b"\n', "CSV changed on the wire")
                elif kind == "analysis":
                    spectrum = struct.pack("<258f", *([-110.] * 258))
                    result = rpc(addr, b"PSD1", struct.pack("<dd", 6e6, 50e3) + spectrum)
                    expect(result == [], "flat spectrum produced a detection")
                # Never trigger a release lookup in this offline test.
                child.stdin.close()
                expect(child.wait(timeout=8) == 0, "service failed on owner EOF")
            finally:
                if child.poll() is None:
                    child.kill()
                    child.wait(timeout=5)


def check(folder):
    def exe(name):
        path = folder / (name + (".exe" if os.name == "nt" else ""))
        expect(path.is_file(), f"missing {path}")
        return path.resolve()

    for kind in ("reports", "updates", "analysis"):
        managed(exe("rustyairsdr-" + kind), kind)
        print(kind, "managed shutdown OK")
    exe("rustyairsdr")
    for args in [["--check"], ["--", "--help"]]:
        start = monotonic()
        run = subprocess.run([exe("rustyairsdr-stack"), *args], timeout=40, check=True,
                             stdout=subprocess.PIPE, text=True, creationflags=FLAGS)
        seen = {address(line.split()[-1]) for line in run.stdout.splitlines()
                if " listening on " in line}
        expect(len(seen) == 3, "expected three distinct listeners")
        for addr in seen:
            with socket.socket() as sock:
                sock.settimeout(1)
                expect(sock.connect_ex(addr) != 0, "a listener survived stack shutdown")
        print("stack", *args, f"OK in {monotonic()-start:.3f} s")


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    check(parser.parse_args().folder)
