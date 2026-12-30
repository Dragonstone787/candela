# Share an adapter

An adapter is one file, so you can just send it to somebody. On the game's page, click **Share** and choose
**Save as a .json file** or **Copy as text**.

The other person opens **Games**, **⋯**, **Import a game…** and drops the file in or pastes the text. Candela shows them
every address, port and file the adapter reads, and saves nothing until they click **Save**. Your push token isn't in
the file, because every PC makes its own.

## Before you send it

- Write in `description` how to set up the game. Everything before the first empty line is shown as text, the rest as
  lines to copy:

  ```json
  {
    "description": "Turn Data Out on in Gameplay & HUD.\n\nIP address 127.0.0.1\nPort 5301"
  }
  ```

- Add the game's program as `process` and, if the game is on Steam, its number as `steam_app`. Then Candela can tell if
  the game is installed, shows its picture and reads nothing while the game is closed.
- Give every signal and event a description that players understand, because they see it as the title on the game's
  page.
- Remove anything personal. A path could contain your name, so write `%USERPROFILE%` there, and leave out the addresses
  of your other computers.
- Use `127.0.0.1` as the address, because Candela warns people about addresses outside their PC.
- Import the file yourself, play for a while and watch `candela events`.

If you want your name in the file, use fields that start with `_`, which Candela ignores:

```json adapter
{
  "_author": "your name", "_version": 2,
  "id": "my_racer", "name": "My Racer", "type": "udp_json", "bind": 4123,
  "process": "myracer.exe"
}
```

`_version` is a whole number that you raise each time you publish a change.

## What can't be imported

Candela refuses `script` adapters and any file with `command`, `cwd` or `env`, because those start a program. People
have to put such a file into the `adapters` folder themselves, so don't use `script` if you want many people to use your
adapter. A mod that writes a file, or a program that sends to [`udp_json`](adapter-reference.md#type-udp_json), is fine.

Files over 256 KB are refused too, and so are adapters with the id of a built-in game, because they would replace that
game.

## Get it into Candela

Templates come with Candela, so everybody sees the game's tile and only has to click **Add**. Your adapter can become
one if the game publishes the data itself or through a well-known mod, if you have played with it, and if nothing in it
breaks the game's rules. Open an issue or a pull request with the file.

In the code, save it as `crates/candela-games/src/templates/<id>.json` and add it to `FILES` in
`crates/candela-games/src/templates.rs`. The tests load every template. If you want better looks than those Candela
guesses, add them to `GAME_PACKS` in `web/js/lib/game-library.js`.
