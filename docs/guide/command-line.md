# Command line

You don't need the command line for everyday use. It helps when something is wrong, on a server, and for shortcuts on
Linux.

On Linux and macOS, type `candela` and the command. On Windows, use the full path:

```
& "C:\Program Files\Candela\candela.exe" probe
```

If you installed Candela only for yourself, the folder is `%LOCALAPPDATA%\Programs\Candela`.

| Command | What it does |
|---|---|
| `candela open` | Opens Candela and signs the browser in |
| `candela probe` | Lists what Candela sees on this PC, and changes nothing |
| `candela probe astral` | Reads the power detector of an ASUS ROG Astral card once, to compare with GPU Tweak III |
| `candela report` | Prints the [problem report](troubleshooting.md#report-a-problem) |
| `candela events` | Shows live what a game sends and which lights that starts |
| `candela gpu-stock` | Puts every graphics card back to its stock clocks |
| `candela theme reset` | Goes back to Candela's own look |
| `candela token` | Prints the token that scripts use to [sign in](../develop/api/README.md#signing-in-on-this-pc) |
| `candela --help` | Lists every command |

## Do what a hotkey does

`candela do` changes something in the Candela that is running, just like a [hotkey](hotkeys.md):

| Command | What it does |
|---|---|
| `candela do lighting_toggle` | Lights on or off |
| `candela do brightness 50` | Brightness to 50 % |
| `candela do brightness_up` | Brighter (`brightness_down` for darker) |
| `candela do profile "Movie night"` | Run a profile |
| `candela do profile_next` | The next profile |
| `candela do cooling performance` | Cooling to `quiet`, `balanced` or `performance` |
| `candela do gpu_stock` | Graphics cards to stock |

`candela do --list` prints all of them.

## Shortcuts on Linux

Candela can't make hotkeys of its own on Linux. Add a shortcut in your desktop's settings instead and give it one of the
commands above, for example `candela do lighting_toggle`.
