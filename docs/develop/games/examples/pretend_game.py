#!/usr/bin/env python3
"""Lantern Rally: a pretend racing game that publishes its state, as real games do.

It has no picture. It runs a short race over and over, says in this window what
happens, and answers http://127.0.0.1:8123/state with the state as JSON. Needs
Python 3 and nothing else. Stop it with Ctrl+C.

    python3 pretend_game.py                    answer on port 8123 (type http_poll)
    python3 pretend_game.py --udp 4123         also send datagrams (type udp_json)
    python3 pretend_game.py --push ADDRESS     also post to an address (type http_push)
    python3 pretend_game.py --log race.log     also write a log file (type file)
    python3 pretend_game.py --speed 5          everything five times as fast
"""

import argparse
import json
import math
import socket
import threading
import time
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

RACE_S = 60  # one race; then the menu for MENU_S
MENU_S = 6
LAPS = 4


def state_at(seconds):
    """The game's state, `seconds` after it was started."""
    number, t = divmod(seconds, RACE_S + MENU_S)
    if t >= RACE_S:
        return {"race": {"number": int(number) + 1, "phase": "menu"}, "flag": "none"}
    speed = 150 + 60 * math.sin(t / 2.5)
    return {
        "race": {
            "number": int(number) + 1,
            "phase": "grid" if t < 4 else "racing" if t < 56 else "finished",
            "track": "Harbour Loop",
            "lap": min(LAPS, 1 + int(max(0, t - 4) / 13)),
            "laps": LAPS,
        },
        "car": {
            "speed": round(0 if t < 4 else speed, 1),
            "rpm": round(1000 if t < 4 else 2000 + 6000 * ((t * 0.7) % 1)),
            "max_rpm": 8000,
            "fuel": round(max(0, 50 - max(0, t - 4) * 0.95), 1),
            "damage": 0 if t < 22 else 15 if t < 40 else 45,
        },
        "flag": "yellow" if 28 <= t < 34 else "green",
    }


def story(old, new):
    """What just happened, in words, for this window and the log file."""
    race, before = new["race"], old["race"]
    car, car_before = new.get("car", {}), old.get("car", {})
    if race["phase"] != before["phase"]:
        yield f"phase: {race['phase']}"
    if race.get("lap", 0) > before.get("lap", 99):
        yield f"lap: {race['lap']} of {race['laps']}"
    if car.get("damage", 0) > car_before.get("damage", 99):
        yield f"crash: damage {car['damage']}"
    if new["flag"] != old["flag"]:
        yield f"flag: {new['flag']}"
    if car.get("fuel", 99) < 10 <= car_before.get("fuel", 0):
        yield "fuel: nearly empty"


def main():
    args = argparse.ArgumentParser(description="Lantern Rally, a pretend racing game.")
    args.add_argument("--port", type=int, default=8123)
    args.add_argument("--udp", type=int, metavar="PORT")
    args.add_argument("--push", metavar="ADDRESS")
    args.add_argument("--log", metavar="FILE")
    args.add_argument("--speed", type=float, default=1)
    args = args.parse_args()
    started = time.monotonic()

    def now():
        return state_at((time.monotonic() - started) * args.speed)

    class Answer(BaseHTTPRequestHandler):
        def do_GET(self):
            body = json.dumps(now(), indent=2).encode()
            self.send_response(200 if self.path == "/state" else 404)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(body if self.path == "/state" else b"{}")

        def log_message(self, *_):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", args.port), Answer)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    print(f"Lantern Rally is running: http://127.0.0.1:{args.port}/state (Ctrl+C stops it)", flush=True)

    udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    old = state_at(0)
    while True:
        time.sleep(0.1)
        new = now()
        data = json.dumps(new).encode()
        for line in story(old, new):
            print(time.strftime("%H:%M:%S"), line, flush=True)
            if args.log:
                with open(args.log, "a", encoding="utf-8") as log:
                    log.write(line + "\n")
        if args.udp:
            udp.sendto(data, ("127.0.0.1", args.udp))
        if args.push:
            request = urllib.request.Request(args.push, data, {"Content-Type": "application/json"})
            try:
                urllib.request.urlopen(request, timeout=1).close()
            except OSError as problem:
                print("push failed:", problem, flush=True)
        old = new


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        pass
