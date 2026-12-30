# Tutorial: connect a game

Here you connect a racing game to Candela, so that your lights flash when you crash. You don't have to
program anything, and you don't need a game either, because a small script pretends to be one. The steps are the same
with a real game. Allow about half an hour.

You need:

- Candela, or its [demo](../fake-devices.md#the-demo) if you don't want your own lights to join in. The demo has pretend
  devices and its own settings.
- Python 3 for the pretend game. On Windows, get it from python.org or the Microsoft Store.
- The file [`examples/pretend_game.py`](examples/pretend_game.py), saved anywhere.

## 1. Start the game

Open a terminal in the folder where you saved the file and run it. On Windows, write `python` instead of `python3`.

```sh
python3 pretend_game.py
```

The game is called Lantern Rally and has no picture. It runs a one-minute race over and over and prints what happens:

```text
phase: grid
phase: racing
crash: damage 15
flag: yellow
```

Leave it running. If a minute is too long for you, start it with `--speed 5`.

## 2. Look at its data

Open <http://127.0.0.1:8123/state> in your browser. During a race you see something like this:

```json
{
  "race": { "number": 1, "phase": "racing", "track": "Harbour Loop", "lap": 2, "laps": 4 },
  "car": { "speed": 187.4, "rpm": 5240, "max_rpm": 8000, "fuel": 36.2, "damage": 15 },
  "flag": "green"
}
```

When you reload the page, the numbers change. All Candela needs is an address like this one, which returns the state of
the game as JSON.

Now wait for the break between two races and reload again. The `car` is gone:

```json
{ "race": { "number": 1, "phase": "menu" }, "flag": "none" }
```

In step 5 you'll use the missing `car` to tell a race from the menu.

> With a real game, this step is most of the work. [Find the game's data](overview.md#find-the-games-data) tells you where to look
> and which type you need.

## 3. Add it to Candela

1. Open **Games**, click **⋯** at the top right and then **Add a game of your own…**
2. Fill in the form:

   | Field | Value |
   |---|---|
   | **Id** | `lantern_rally` |
   | **Source** | **Polls a local web server (http_poll)** |
   | **Address** | `http://127.0.0.1:8123/state` |

3. Click **Create**.

The game's page opens. Under **Live** it says **Running**, **In a match** and "No values right now", because Candela can
read the game but doesn't know yet what you want from it.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../../images/tutorial-new-dark.webp">
  <img alt="The page of the game right after it was added" src="../../images/tutorial-new-light.webp">
</picture>

## 4. Pick the numbers

A number that Candela follows is called a signal. Lights, gauges and the on-screen display can use it.

Click **Edit data source** and change the **Definition** to this:

```json adapter
{
  "id": "lantern_rally",
  "name": "Lantern Rally",
  "type": "http_poll",
  "url": "http://127.0.0.1:8123/state",
  "interval_ms": 100,
  "signals": [
    { "name": "speed", "path": "/car/speed", "description": "Speed", "unit": "km/h", "range": [0, 250] },
    { "name": "fuel", "path": "/car/fuel", "description": "Fuel left", "unit": "l", "range": [0, 50] }
  ],
  "events": []
}
```

When you save it, **Live values** shows both numbers moving.

`path` says where the number is, in a notation called JSON Pointer. `/car/speed` is the `speed` inside `car`. Lists
start at 0, so `/players/0/health` is the health of the first player.

`range` is the lowest and the highest value you expect, and a gauge uses them as its two ends. `interval_ms` sets how
often Candela asks for the state, here ten times a second. If you leave it out, Candela asks four times a second.

The signal you call `speed` in this file is `lantern_rally.speed` everywhere else in Candela, so two games can both have
a speed.

## 5. Tell a race from the menu

Candela can do one thing while the game is only open and another while you're playing. So that it can tell the two
apart, add two more lines after `interval_ms`:

```json
{
  "in_match": "/car",
  "detail": "/race/track"
}
```

`in_match` points at something that's only there, or only true, while you play. The menu has no `car`, so `/car` works.
`detail` points at a text to show next to **In a match**, here the name of the track.

> `/race/phase` wouldn't work for `in_match`, because in the menu it's the text `"menu"`, and every text that isn't
> empty counts as yes.

Save, and watch **Live**. During a race it says **In a match** and "Harbour Loop", and in the menu both disappear.

## 6. Calculate a number the game doesn't have

A rev light has to know how close you are to the limit, as a number from 0 to 1. The game only has `rpm` and `max_rpm`,
so let Candela divide one by the other:

```json
{
  "divide": [
    { "as": "revs", "value": "/car/rpm", "by": "/car/max_rpm" }
  ]
}
```

The result is at `/revs`. Add it as a third signal:

```json signal
{ "name": "revs", "path": "/revs", "description": "Revs out of the most", "range": [0, 1] }
```

This works with every car, because each one brings its own limit.

## 7. Find the moments

Something that happens once, like a crash or a new lap, is called an event. Candela finds events by watching a value.
Replace `"events": []` with this:

```json events
[
  { "name": "race_start", "path": "/race/phase", "on": "match", "pattern": "^racing$",
    "description": "The race starts" },
  { "name": "lap", "path": "/race/lap", "on": "increase", "description": "A new lap" },
  { "name": "crash", "path": "/car/damage", "on": "increase", "scale": 0.02, "cooldown_ms": 500,
    "description": "You hit something: the value is how badly, from 0 to 1" },
  { "name": "yellow_flag", "path": "/flag", "on": "match", "pattern": "^yellow$",
    "description": "Yellow flag" },
  { "name": "low_fuel", "path": "/car/fuel", "on": "below", "threshold": 10,
    "when": { "path": "/race/phase", "equals": "racing" },
    "description": "Less than 10 litres left" }
]
```

| Event | When it fires |
|---|---|
| `race_start` | The text becomes exactly `racing`. `pattern` is a regular expression, where `^` is the start and `$` the end |
| `lap` | The number goes up |
| `crash` | The damage goes up. The event's value is the increase times `scale`, so 15 damage gives 0.3, which is a light hit |
| `yellow_flag` | The text becomes `yellow` |
| `low_fuel` | The number drops below 10, but only during a race, because of `when` |

Because of `cooldown_ms`, a crash whose damage is counted in several steps only flashes once.

`description` is shown to people, so write it for them. Candela reads it too. Because the one for the crash says "the
value is", Candela knows that a bigger value is worse and suggests a flash that gets stronger with it.

Candela takes the first state it reads as the starting point, so you don't get a `lap` when you add the adapter in the
middle of a race.

When you save it, **Events (5)** under **Live** lists them. Now watch the terminal. Right after the game prints
`crash: damage 15`, the **Games** page shows `lantern_rally.crash` with the value 0.3 under **Recent events**.

If you got lost, the finished file is [`examples/lantern_rally.json`](examples/lantern_rally.json).

## 8. Try it without the game

You don't have to wait for a crash to see its light. Click **Try it** next to the event on the game's page.

A script can send any event or number as well. It needs a key, which `candela token` prints:

```sh
T="Authorization: Bearer $(candela token)"
J="Content-Type: application/json"
curl -H "$T" -H "$J" http://127.0.0.1:7733/api/events  -d '{"name": "lantern_rally.crash", "value": 0.8}'
curl -H "$T" -H "$J" http://127.0.0.1:7733/api/signals -d '{"lantern_rally.revs": 0.95}'
```

In PowerShell, run this in the folder Candela is installed in:

```powershell
$h = @{ Authorization = "Bearer $(.\candela.exe token)" }
$crash = '{"name": "lantern_rally.crash", "value": 0.8}'
Invoke-RestMethod http://127.0.0.1:7733/api/events -Method Post -Headers $h -ContentType application/json -Body $crash
```

While the game is running, a number you send only lasts until the game's next answer overwrites it.

`candela events` (in PowerShell `.\candela.exe events`) shows live what comes from the game and what Candela does with
it:

```text
effects  lantern_rally.crash (value 0.3) → flash #ff0000, 0.6 s on all devices
```

If it says `no effect: none is set up for this event`, your adapter works and you only have to choose the lights.

## 9. Choose the lights

On the game's page, under **Lights when things happen**, click **Recommended**.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../../images/tutorial-looks-dark.webp">
  <img alt="Lights when things happen, with Recommended chosen" src="../../images/tutorial-looks-light.webp">
</picture>

Candela guesses from the name and the description what each event is. The start of the race gets a white sweep, low fuel
pulses in amber, and a crash flashes red, harder if the crash was worse. The new lap and the yellow flag stay dark,
because most people don't want a flash for those. **Intense** lights all five, and you can also pick a look for each
event from its list.

For this guess to work, use names that say something. Candela understands `crash`, `low_fuel`, `died`, `goal` and
`kill`, but not `evt_17`.

## 10. Make a rev light

A signal can control a light all the time. To make a rev light across your devices:

1. Open **Lighting**, click **Add layer** and choose **Gauge** under **Live data**.
2. Click the **⚡** next to **Value** in the settings on the right.
3. Type `revs` under **Reading** and pick it.
4. Set **Lowest at** to 0 and **Highest at** to 1.

Don't skip the last step. When you change the reading, the old limits stay. If the gauge showed a temperature before,
they're usually 30 to 90, and then the bar doesn't move.

## 11. Share it

Click **Share** on the game's page and then **Save as a .json file**. Others can open the file with **Games**, **⋯**,
**Import a game…**, and they see what it reads before they save it. Read [Share an adapter](sharing-an-adapter.md)
before you publish one.

## With your own editor

Each adapter is a JSON file that you can edit in any editor you like. **Games**, **⋯**, **Data source files…** shows the
folder:

| System | Folder |
|---|---|
| Windows | `%APPDATA%\candela\adapters` |
| Linux | `~/.config/candela/adapters` |
| macOS | `~/Library/Application Support/candela/adapters` |

The file is named after the adapter's id, here `lantern_rally.json`. After you save it, click **Read the files again**
in the window that shows the folder. If there's a mistake, the window shows it with the name of the file.

When you save an adapter in the program, the program writes the file again and sorts its keys alphabetically.

## If something doesn't work

| You see | Check this |
|---|---|
| **Not running** and an error under **Data source** | Is the game running? Can you open the address in your browser? |
| **Running**, but "No values right now" | Compare the `path` with the JSON. Upper and lower case matter |
| Values, but no events | Run `candela events`. The first value is only the starting point |
| Events, but no light | Did you choose a look? Is the right profile active? |
| `unknown field …, did you mean …?` | That's a typo. Candela refuses fields it doesn't know instead of ignoring them |

If your game sends UDP, writes a log or does something else, look up the type for it in the
[reference](adapter-reference.md). If its data needs a login or a calculation, write a [script](script-adapters.md).
