"""Runs a program on Windows and looks for its network connections, many times a second.

    python lab/watch_connections.py murmur transcribe talk.wav --output talk.txt
    python lab/watch_connections.py --control

It needs only Python 3.9 or newer, and no administrator rights. It asks Windows for its tables of
TCP connections and UDP ports (IPv4 and IPv6) again and again until the program ends, and prints
every entry that belongs to the program.

--control shows how much it can miss: a small program opens 100 connections inside this computer
for 5 ms each, and the script counts how many of them it saw.

What it cannot see: a connection that opens and closes between two looks, network traffic that
Windows or another program does on behalf of this one (looking up the address of a server is an
example), programs that it starts, and anything that it does at another time. Turning the network
off is the stronger test of whether a program needs it.
"""

import ctypes
import socket
import struct
import subprocess
import sys
import threading
import time

V4, V6 = 2, 23
# name, function, kind of table, address family, size of a row, and in it the places of the process
# number, the local port and the port at the other end
TABLES = [
    ("TCP", "GetExtendedTcpTable", 5, V4, 24, 20, 8, 16),
    ("TCP", "GetExtendedTcpTable", 5, V6, 56, 52, 20, 44),
    ("UDP", "GetExtendedUdpTable", 1, V4, 12, 8, 4, None),
    ("UDP", "GetExtendedUdpTable", 1, V6, 28, 24, 20, None),
]
CONTROL = """
import socket, sys, time
for _ in range(100):
    with socket.create_connection(("127.0.0.1", int(sys.argv[1]))):
        time.sleep(0.005)
"""


def look(library, process):
    """All entries of this process: kind, address family, own port, port at the other end."""
    found = set()
    for name, function, kind, family, size, owner, port, other in TABLES:
        length = ctypes.c_ulong(1 << 16)
        while True:
            table = ctypes.create_string_buffer(length.value)
            ask = getattr(library, function)
            code = ask(table, ctypes.byref(length), False, family, kind, 0)
            if code != 122:  # 122: the table has grown and needs more room
                break
        if code:
            sys.exit(f"{function} failed with Windows error {code}")
        rows = table.raw
        for at in range(4, 4 + size * struct.unpack_from("<I", rows)[0], size):
            if struct.unpack_from("<I", rows, at + owner)[0] == process:
                ports = [
                    struct.unpack_from(">H", rows, at + p)[0] if p else 0
                    for p in (port, other)
                ]
                found.add((name, "IPv4" if family == V4 else "IPv6", *ports))
    return found


def watch(command):
    """Runs the command. Returns its exit code, the seconds, the looks, the longest time between
    two of them, and what was found."""
    library = ctypes.WinDLL("iphlpapi")
    began = last = time.perf_counter()
    program = subprocess.Popen(command)
    looks, longest, found = 0, 0.0, set()
    while program.poll() is None:
        found |= look(library, program.pid)
        now = time.perf_counter()
        looks, longest, last = looks + 1, max(longest, now - last), now
    return program.returncode, last - began, looks, longest, found


def control():
    with socket.create_server(("127.0.0.1", 0)) as server:

        def answer():
            while True:
                try:
                    server.accept()[0].close()
                except OSError:
                    return

        threading.Thread(target=answer, daemon=True).start()
        port = server.getsockname()[1]
        # in a virtual environment sys.executable only starts the real Python, as another process
        python = getattr(sys, "_base_executable", None) or sys.executable
        result = watch([python, "-c", CONTROL, str(port)])
    seen = {entry[2] for entry in result[4] if entry[3] == port}
    print(f"Saw {len(seen)} of 100 connections that were open for 5 ms each.")
    return result


def main():
    command = sys.argv[1:]
    if sys.platform != "win32" or not command or command[0] in ("-h", "--help"):
        sys.exit(__doc__)
    code, seconds, looks, longest, found = (
        control() if command == ["--control"] else watch(command)
    )
    print(
        f"Looked {looks} times in {seconds:.1f} s, at most {1000 * longest:.0f} ms apart. "
        f"Exit code of the program: {code}."
    )
    if command != ["--control"]:
        for name, family, port, other in sorted(found):
            print(f"{name} {family}, own port {port}, port at the other end {other}")
        if not found:
            print("Found no TCP connection and no UDP port of this program.")


if __name__ == "__main__":
    main()
