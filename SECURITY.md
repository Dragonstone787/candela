# Security

Candela often runs with administrator rights, controls hardware and installs its own updates, so a hole in it can do
real damage. If you find one, please tell us before you tell anybody else.

## Report a problem

Please don't open a public issue. Go to the **Security** tab of the repository on GitHub and choose **Report a
vulnerability**. Your report is private there.

Tell us what an attacker needs, for example a program running under your account, a website you visit or another
computer on the network. Then describe what they can do with it and how to reproduce it. A proof of concept helps.

The maintainer answers as soon as they can. The fix comes out in a new release, and the release notes name you unless
you don't want that. Please keep the details to yourself until then. Only the newest release gets fixes, because Candela
updates itself and almost everybody runs that one.

## What we want to hear about

If you're not sure whether something counts, report it.

### The website and the API

Candela's website is at `http://127.0.0.1:7733` unless you change it.

- A website you visit, another computer on the network or DNS rebinding can change settings, run something or read
  private data.
- There's a way around the [request checks](docs/develop/api/README.md#request-checks) for `Host`, `Origin` and
  `Sec-Fetch-Site`, or around the [pairing](docs/develop/api/README.md#pairing) with other computers, on the network or
  through Tailscale. That includes how Candela compares the pairing codes.
- Another computer can use something that [only works on this PC](docs/develop/api/README.md#this-pc-only), such as
  administrator rights, ending programs, captures or the settings.
- Candela listens on the PC's Tailscale address although the switch for it is off, or it also opens another address.
- One of the [security headers](docs/develop/api/README.md#security-headers) is missing or too weak (content security
  policy, framing, MIME sniffing, referrer).

### Administrator rights on Windows

Candela can start with administrator rights through a login task. A program without these rights must not be able to run
code with them through Candela, or to read, write, move or delete a file it can't reach itself. It can try that with:

- files Candela reads, such as the settings, the adapters or the program folder of an installation for one user
- links in Candela's folders, including the one for the logs
- script adapters, and `file` adapters that name a file only administrators may read
- winget and the repository for updates (`updates.repo`)
- programs that start together with a game (`games.companions`), which Candela starts through Explorer without the
  rights
- the game libraries that Candela copies into Windows' system folders
- `candela update --install` and `--autostart-task` when they run with administrator rights

### Updates and installers

- Candela installs an update that isn't a release of its repository, puts files outside the program folder or goes wrong
  when it swaps the versions or goes back to the old one. The checksums, their signature (`SHA256SUMS`,
  `SHA256SUMS.minisig`) and the updater's journal are there to prevent this. The code is in
  `crates/candela-daemon/src/update.rs` and the folder next to it.
- Candela asks a host other than GitHub's API for updates, or follows an address from GitHub's answer to another one
  (GitHub's own redirects to its download servers aside).
- **Settings › This PC** runs an installer that isn't the exact file we chose from its maker, or a program under your
  account can change the file between the check and the start. The code is in `official.rs`, `official_win.rs` and
  `installers.txt` in `crates/candela-daemon/src/system/`.
- Setup or the uninstaller loads somebody else's DLL while it has administrator rights, or deletes files that aren't
  Candela's.

### Files and packages from other people

- An imported component, device rule or adapter runs something or gets out of its folder. These files may only contain
  data (`crates/candela-daemon/src/shared_files.rs`).
- A [manufacturer's package](docs/makers/README.md) gets out of its sandbox, sends its device a message that isn't on
  its list, or gets a new version that wasn't signed with the same key.

### Games

- The libraries that games load for Razer Chroma, Logitech and LightFX, and the registry entry for the Logitech one.
- Their UDP and REST endpoints, and the pipes through which games with Corsair's SDK reach Candela.

### Hardware

- Candela writes to a device's flash memory without the user asking for it, or runs a fan or pump outside its limits.
- Fans stay slow although a critical temperature should bring them to full speed.
- Somebody can change a graphics card's power limit or clocks from another computer, beyond the card's own limits, or
  without the user asking for it. When Candela starts, only **Apply at start** may change them, and only to the values
  the user saved.

### Private data

- A device capture contains keystrokes, mouse movement or a device the user didn't pick. (With **Keep the keyboard's
  answers** ticked, keys a keyboard sends on its maker's channel can be in it. The page says so.)
- A problem report (**Settings › Expert** or `candela report`) shows a password, a token, an address, a serial number or
  the name of the account.
- Sound, or the name of the song that's playing, leaves the PC.
- Another computer gets to see the pairing code or the push token of an adapter.

### Other accounts on the same PC

- Another account can read your settings, with the pairing code and other passwords in them, or the secret in your
  instance file.
- Its program can pass for your Candela when the tray app or `candela open` looks for it. Candela proves itself in
  `GET /api/status`.
- It can keep your Candela from starting (`crates/candela-daemon/src/instance.rs`).

## What doesn't count

- Attacks that need administrator rights, or the same rights Candela already has. For example, any program under your
  account can change a Candela that's installed only for you. That's why we recommend installing it for all users if it
  runs with administrator rights.
- What a paired computer [is allowed to do](docs/guide/other-computers.md#what-another-device-may-do). A way to do more
  than that, or to get in without pairing, does count.
- Problems in other programs, such as the makers' apps, PawnIO or WebView2, unless Candela makes them worse.
- A program under your account that stops Candela from working. It could just as well end it.
