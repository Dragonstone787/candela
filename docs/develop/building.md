# Building

You can build and run Candela without any RGB hardware, because the demo has pretend devices.

## What you need

- [Rust](https://rustup.rs) and a C compiler for the service. `rust-toolchain.toml` names the right version of Rust,
  which installs itself the first time you use `cargo`.
- Nothing more if you only change the web interface, which has no build step.
- Node 22 or newer for the checks of the web interface.
- Ubuntu or Debian if you want to build the Windows programs on Linux. A script gets the compiler for you.

You don't need any system libraries on Linux.

## Run the demo

```sh
git clone https://github.com/Dragonstone787/candela.git
cd candela
cargo run -p candela-daemon -- --demo --no-hid --web-dir web \
    --config demo/config.json --open-local-api
```

The first build takes a few minutes. When Candela is running, open <http://127.0.0.1:7733>.

If Candela is installed on the PC, quit it first. Only one can run at a time, and that includes the demo, because two
would fight over the hardware. If you start a second one, it tells you so and stops.

| Option | What it does |
|---|---|
| `--demo` | Adds pretend devices, screens and sensors, and opens no real graphics card |
| `--no-hid` | Leaves your real USB devices alone |
| `--web-dir web` | Reads the web interface from the folder, so you see a change after a reload |
| `--config demo/config.json` | Uses its own settings and leaves your real ones alone |
| `--open-local-api` | Lets every program and browser on this PC in without signing in. Only use it for tests |

Git doesn't ignore the `demo/` folder, so delete it when you're done or put it somewhere else.
[Fake devices](fake-devices.md#the-demo) says what stays real in a demo.
`cargo run -p candela-daemon -- --help` lists all options.

## Run it with your own devices

```sh
cargo run --release -p candela-daemon
```

This runs Candela with your own settings and opens your devices. To open the web interface and sign in, run this in a
second terminal:

```sh
cargo run --release -p candela-daemon -- open
```

`open` only signs you in to a service with your own settings, not to one you started with `--config`. On Linux you need
[permissions](../linux-permissions.md) for the USB devices.

The finished program is `target/release/candela`, which has the web interface inside.

## Three workspaces

| Folder | What it is | Build it with |
|---|---|---|
| `crates/` | The service and its crates | `cargo build` |
| `app/candela-app` | The Windows tray app | `cargo build --manifest-path app/candela-app/Cargo.toml --target-dir target` |
| `app/candela-setup` | The installer and uninstaller | `cargo build --manifest-path app/candela-setup/Cargo.toml --target-dir target` |

They're separate so that you don't need window libraries to build the service on Linux. The two apps build on Linux as
well, just without their Windows parts.

Keep in mind that `cargo test --workspace` only covers the first one, while `scripts/test-all.sh` runs the tests of all
three.

## On Windows

With a normal Rust installation, `cargo build --release -p candela-daemon` is enough. Our releases use the GNU toolchain
(`x86_64-pc-windows-gnu`).

## Windows from Linux

We build the releases like this:

```sh
scripts/build-windows.sh
```

The first time, the script downloads the MinGW-w64 compiler to `~/.cache/candela-mingw`, which doesn't need root. You
get the service, the tray app, the uninstaller, the game libraries and the audio plugin in `dist/windows/`.

If you only want to check code for Windows, this is faster:

```sh
mingw=~/.cache/candela-mingw/root/usr
PATH="$mingw/bin:$PATH" \
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="$mingw/bin/x86_64-w64-mingw32-gcc-win32" \
CC_x86_64_pc_windows_gnu="$mingw/bin/x86_64-w64-mingw32-gcc-win32" \
AR_x86_64_pc_windows_gnu="$mingw/bin/x86_64-w64-mingw32-ar" \
    cargo clippy --target x86_64-pc-windows-gnu -p candela-daemon --all-targets -- -D warnings
```

Use the name of the crate you changed in this command. The normal build on Linux skips everything under
`#[cfg(windows)]`, so do this before every pull request that changes such code.

## macOS

You can only build for macOS on a Mac, for Apple silicon and Intel. Build the service as on Linux, with
`cargo build --release -p candela-daemon`. The Mac version has no tray app, no RAM or graphics card lighting, no
graphics card readings, no on-screen display, no screen or sound capture and no device capture.

On Linux you can at least check the code for macOS, because `cargo check` doesn't link. You need
`rustup target add aarch64-apple-darwin` and a stand-in for Apple's C compiler. For that, write a script called
`fake-cc` that prints `clang` when it's called with `-E`, and otherwise makes an empty file at the path after `-o`.

```sh
CC_aarch64_apple_darwin=fake-cc AR_aarch64_apple_darwin=ar RUSTC_WRAPPER= \
    cargo clippy --target aarch64-apple-darwin --workspace --all-targets
```

## When the disk fills up

`target/` grows to many gigabytes. `cargo clean` deletes it, and the next build makes it again.

## Common problems

| Message | What to do |
|---|---|
| "Another Candela … already drives this computer's devices" | Quit the other one with **Quit Candela** in the tray menu, or stop the service |
| "This browser isn’t signed in to Candela on this PC" | Use `candela open`, or start with `--open-local-api` for tests |
| "cannot open /dev/hidraw…" | Set up the [permissions on Linux](../linux-permissions.md) |
| You changed a file of the web interface and see no difference | Start with `--web-dir web`. A new file has to be [added to a list](website.md#add-a-file) first |
