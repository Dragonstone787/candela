"""A script adapter's program: prints one JSON object per line, and Candela reads them.

This one makes its numbers up. A real one would read a file, a web page or a
port of the game's in place of `read_the_game()`.
"""

import json
import math
import sys
import time


def read_the_game(seconds):
    """Stands in for asking the game: heat from 0 to 1, and an alarm above 0.9."""
    heat = 0.5 + 0.5 * math.sin(seconds)
    return {"heat": round(heat, 2), "alarm": heat > 0.9}


def send(line):
    print(json.dumps(line), flush=True)  # flush: a line that waits in a buffer is a light that comes late


print("reading the game", file=sys.stderr)  # text on stderr goes to the adapter's log
send({"status": {"in_match": True, "detail": "Reactor 2"}})
alarm = False
while True:
    game = read_the_game(time.time())
    send({"signals": {"heat": game["heat"]}})
    if game["alarm"] and not alarm:
        send({"event": "alarm", "value": game["heat"], "text": "Reactor 2 is hot"})
    alarm = game["alarm"]
    time.sleep(0.1)
