# Script adapters

If none of the other [types](adapter-reference.md) fits, Candela can start a program of yours and read what it prints.
You need that when the data requires a login or a calculation, or has a format of its own. The program can be in any
language, and the examples here are in Python.

On Windows, a script doesn't run while Candela has administrator rights. The script would get those rights too, and any
other program could use them by changing the adapter's file. In that case the game's page says "Doesn't run while
Candela has administrator rights". If you or your users run Candela like that, let the program [send to
Candela](#let-your-program-send-instead) instead.

## An example

[`examples/my_game.py`](examples/my_game.py) makes up its numbers, so you can try it without a game. This is the main
part:

```python
def send(line):
    print(json.dumps(line), flush=True)

send({"status": {"in_match": True, "detail": "Reactor 2"}})
while True:
    game = read_the_game(time.time())
    send({"signals": {"heat": game["heat"]}})
    if game["alarm"] and not alarm:
        send({"event": "alarm", "value": game["heat"], "text": "Reactor 2 is hot"})
    alarm = game["alarm"]
    time.sleep(0.1)
```

The adapter file that goes with it looks like this:

```json adapter
{
  "id": "my_game",
  "name": "My game",
  "type": "script",
  "command": ["python3", "my_game.py"],
  "signals": [ { "name": "heat", "description": "Reactor heat", "range": [0, 1] } ],
  "events": [ { "name": "alarm", "description": "The reactor is hot" } ]
}
```

1. Put both files into the `adapters` folder. **Games**, **⋯**, **Data source files…** shows you where it is. On
   Windows, write `python` or the full path of `python.exe` in `command`.
2. Click **Read the files again**.
3. Open the game's page. `my_game.heat` goes up and down.

An exported setup and Candela's backups hold `my_game.json` but not the program, and no import puts a script adapter on
a PC, so copy both files yourself. An import or a restore leaves them where they are.

The signals and events don't have a `path` here, because the program sends them by name. They're only listed so that
Candela can offer them to the user.

## What your program prints

Print one JSON object per line to standard output:

```json
{"signals": {"rpm": 5400, "gear": 3}}
```
```json
{"signal": "rpm", "value": 5400}
```
```json
{"event": "kill", "value": 1.0, "text": "Destroyed a tank"}
```
```json
{"status": {"in_match": true, "detail": "Harbour Loop"}}
```

Leave the adapter's id out of the names, so write `rpm` and not `my_game.rpm`. An event doesn't need `value` or `text`,
and a text is cut after 200 characters.

Candela treats any other JSON object as a document and looks in it for the signals and events in your file that have a
`path`. So your program can also just fetch the data and print it, and the adapter file does the rest.

Lines that aren't JSON go to the adapter's log, and so does everything on standard error, which helps when you look for
mistakes.

Flush after every line (`flush=True`), or the lines wait in a buffer and the lights are late. For Python, Candela turns
the buffering off with `PYTHONUNBUFFERED=1`, but in other languages you have to do that yourself.

## How Candela runs it

The program runs in the `adapters` folder, or in the folder you put into `cwd`. Candela starts it when Candela itself
starts, or together with the game if the adapter names the game's `process`. When Candela or the game ends or you change
the adapter, the program ends too, along with any programs it started.

If the program stops by itself, Candela starts it again after 1 second, then after 2, 4 and so on up to 60. Once the
program has run for a minute, the wait goes back to 1 second.

If the program prints nothing for 5 seconds (`stale_ms`), the game counts as not running, so send your signals now and
then even if they haven't changed. Besides the signals in the file, Candela keeps up to 512 others that the program
sends by name.

## Let your program send instead

You can also start the program yourself and have it send to Candela. That also works while Candela has administrator
rights.

The easiest way is an adapter with [`udp_json`](adapter-reference.md#type-udp_json). It takes the same lines, sent as
datagrams, needs no password and only listens to this PC:

```python
import json, socket
out = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
out.sendto(json.dumps({"signals": {"heat": 0.7}}).encode(), ("127.0.0.1", 4123))
```

You can also use the API without an adapter. For that you need the key from `candela token`:

| | |
|---|---|
| `POST /api/signals` | `{"my_game.heat": 0.7}`. A signal disappears after 30 seconds. Add `"ttl": 600` to keep it for ten minutes |
| `POST /api/events` | `{"name": "my_game.alarm", "value": 0.9, "text": "Reactor 2 is hot"}` |

Both need the headers `Authorization: Bearer …` and `Content-Type: application/json`. The tutorial has [commands to
copy](adapter-tutorial.md#8-try-it-without-the-game).

For a game, use the adapter. The game then gets its own page with a picture and looks to choose from, and you can share
the adapter as a file.
