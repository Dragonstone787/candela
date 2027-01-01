# Your devices in Candela

This is for manufacturers. You keep your own repository and publish a signed package in its releases. Candela downloads
the package from there and drives your devices with your code. We don't take anything of yours into our repository, and
you decide when a new version comes out.

## How it works

You describe your products in a file, `maker.json`, and write a module, which is a small WebAssembly program in the
language of your choice. The file also lists every message the module may send. Then you sign the package with your own
key and publish it as a release on GitHub.

Candela shows your products on the Modules page and looks for new versions once a day. Your module runs in a sandbox
without files or network and can only reach your device. Candela compares each message with your list and drops the ones
that aren't on it. Later versions have to be signed with the same key.

`maker.json` can also say what belongs on your product's own page. Candela draws that page with its own controls, on the
PC and on a phone. If your product has a screen, describe it there too, and Candela shows its dashboards, pictures and
videos on it. The file has [everything about your products](package.md), with their pictures and pages. [The
module](module.md) is the code that talks to them, and [new firmware](firmware.md) explains how Candela installs yours.

If your product works exactly like one that Candela already drives, you don't need any code. One line in `maker.json`
says [which one](package.md#products).

## The kit

`candela-maker` is one program for all of it. It starts a project, builds it, shows it in Candela while you write, and
packs and signs it. Build it from Candela's source code with [Rust](https://rustup.rs):

```sh
cargo install --path crates/candela-maker --features kit
```

| Command | What it does |
|---|---|
| `new` | Makes a project to start from, with the library `candela-sdk` in it |
| `build` | Builds the module |
| `check` | Looks for mistakes and says where they are |
| `try` | Runs the module on a practice device and prints what it sends. With `--device`, on the real one |
| `dev` | Shows the package in a Candela of its own, and again after every change |
| `key`, `pack`, `show` | Makes your key, packs and signs, says what a package is |
| `firmware` | Signs your list of [firmware versions](firmware.md) |
| `library` | Puts the kit's library into a project, over an older one |

## The first package

1. Run `rustup target add wasm32-unknown-unknown` once, then start the project:

   ```sh
   candela-maker new acme-hub acme "Acme Lighting" "Acme Hub" 1209:0001
   ```

   `acme` is your id. It never changes, because users' settings depend on it. The last value is your device's USB id.
2. Write your device's protocol in `src/module.rs` ([the module](module.md) explains how), and list what it sends in
   `maker.json` ([all fields](package.md)).
3. Try it. You don't need any hardware for this:

   ```sh
   candela-maker build acme-hub
   candela-maker try acme-hub
   candela-maker dev acme-hub
   ```

   The practice device answers what `practice/<product>.json` says:

   ```json
   [
     { "when": "00 80", "answer": "80 01 03 00" },
     { "feature": "05", "answer": "05 01 02 03" }
   ]
   ```

   `when` is how your message starts, including the report id. `answer` is what your module reads, just as it would come
   from the device. `dev` needs Candela on the PC. It starts a second Candela with settings of its own, which touches no
   device.
4. Run it on the real device with `candela-maker try acme-hub --device`. Quit Candela and your own software first.
5. Make your key. You only do this once:

   ```sh
   candela-maker key acme.key
   ```

   Keep a copy offline and never publish the key, because anybody who has it can publish packages in your name. If you
   lose it, the PCs that already have your package won't accept any new version.
6. Pack and sign the package:

   ```sh
   candela-maker pack acme-hub acme.key
   ```

   You get `acme-1.0.0.candela-maker`. Open **Modules › Add package** in Candela and choose the file.

[`makers/example`](../../makers/example) is a complete package for a hub that doesn't exist, with two strips, a fan, a
pump and a screen, a page of its own, texts in five languages and new firmware. For it there's a [fake
hub](../develop/fake-usb-devices.md) that you can attach to a second PC.

If your key is in [minisign](https://jedisct1.github.io/minisign/) or in a hardware module, use `zip` and `join` instead
of `pack`. Then the kit never sees the secret key.

## Publish it

1. Make a public repository on GitHub. You can put your source code there, but you don't have to, because Candela only
   looks at the releases.
2. Make a release with the version as its tag, for example `v1.0.0`, and add `acme-1.0.0.candela-maker`. Users see
   the text of the release under **What's new**.
3. Put this link on your website. It opens Candela with your repository filled in:
   `http://127.0.0.1:7733/#/modules/add/your-name/your-repository`

Users can also type the address of your repository under **Modules › Add package**. They see your products and all
messages before they add anything.

## New versions

Raise `version` in `maker.json`, pack the package again and make a new release. If you mark it as a pre-release on
GitHub or name it `1.1.0-beta.1`, only people who chose test versions get it.

Candela looks for it once a day. If somebody lets Candela install updates by itself, that includes yours. Everybody else
can choose **Install**, **Later** or **Skip**.

If a version can do more than the one before, for example with another USB id, another message, a changed fan or
another way to install firmware, Candela always asks the user first. So list everything you need from the start, but nothing you don't need.

Users can go back to an older version, so leave the old releases online. If the modules of a new version keep crashing
in the first week, Candela goes back by itself.

## Get verified

Your package works without our permission, but it says **Not verified** until you're on Candela's list of manufacturers.
Until then, its fans and pumps only work for users who have turned on experimental drivers. The same goes for devices
that Candela knows to have fans or pumps, and for devices on a serial port or on raw USB.

Before we add you to the list, somebody checks once that your company, your website and your USB ids belong together.
After that your package says **Verified** and shows your logo, and Candela suggests it to people who plug in your device. You still sign
your releases yourself, and we never see them before they come out.

To get on the list, open an issue in Candela's repository with your name, website, repository, public key
(`candela-maker show` prints it) and USB ids. Never send us the secret key.

Each entry has a last day. After it, a version installed from then on says **Not verified** again, while one installed
before stays verified and keeps its fans and pumps. Ask us to renew it in time.

If a version harms devices, we can block it through the list. It then stops at the next daily check and can't be
installed any more, and the users see the reason.

## What a package can't change

- Pumps never run below 20 %, or below your own limit if that's higher. Fans never run below the limit you gave.
- If a module crashes, Candela sends the `safe` messages from `maker.json`, which set the fans to full speed or give
  them back to the device. If Candela itself crashes, the emergency service does the same.
- Messages that your device stores in its memory are limited to 10 in a row and then one every 10 minutes.
- A module never gets keyboard or mouse input, because Candela doesn't open those interfaces for it. Security keys,
  scanners and card readers are never opened for a package either.
- On raw USB, Candela only opens an interface of your own class (`FF`), and only if no driver of the system has it.
- If a module takes too long or needs too much memory, Candela stops it and starts it again. After four crashes it
  leaves the device alone. The time your device takes to answer a message doesn't count. Only waiting for an answer that
  nobody asked for does.
- A package can't change any of Candela's words, or another package's.
- While your firmware is being written, Candela's own update, Setup and the uninstaller wait or refuse.

## Licences

The library `candela-sdk`, `candela.h` and the example are under the plain Apache License 2.0, with no conditions of
Candela's added. Your module and your package are yours, under any licence you like. You may ship Candela with your
products at no extra charge.

## What doesn't work yet

- A web page of your own inside Candela. You [describe](package.md#the-devices-own-page) your product's page, and your
  module [draws](module.md#drawing-areas) what no control can show.
- Input from your device: keys, knobs and buttons that do something on the PC.
- A screen that the PC sees as a disk. No package can take one over.
- Screens that take raw pixels in many transfers without a beginning of their own. Each message has to start with
  something that `maker.json` lists.
- Network devices, and Bluetooth devices that aren't HID.
