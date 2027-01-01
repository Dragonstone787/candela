# Testing

| If you changed | Run |
|---|---|
| One crate | `cargo test -p candela-drivers` with the name of your crate, and clippy for it |
| A driver | `cargo test -p candela-drivers <module name>` |
| The web interface | `npm --prefix web run check` |
| How a page looks or behaves | Also `npm --prefix web run test:browser` |
| These docs | `python3 scripts/check-docs.py` |
| Code for Windows | Clippy [for Windows](building.md#windows-from-linux) |

Clippy has to run without warnings:

```sh
cargo clippy -p candela-drivers --all-targets -- -D warnings
```

Before a pull request, run `scripts/test-all.sh`, which does the tests and clippy for the main workspace, the tray app
and Setup. It takes a while, and one of the tests measures time, so don't keep the computer busy meanwhile. With
`--no-clippy` it only runs the tests.

## Writing tests

Tests never touch real hardware, end other programs or change the system's settings. Put them right next to the code, in
`mod tests` or in a `tests.rs`, and name each one after what it shows, so `a_silent_cooler_ends_the_session` and not
`test_open_2`. If you fix a bug, write a test first that fails without the fix.

### Drivers

In a driver's tests, a mock takes the place of the device, records what the driver sends and returns the answers you
set. [Write a driver, step 8](devices/a-new-driver.md#step-8-a-pretend-device-for-the-tests) shows how. Every driver
needs a test that nothing outside its allow-list can be sent.

You can also record a conversation with a real device and play it back in a test. That's called a [replay
trace](devices/capturing.md#replay-traces).

### The HTTP API

The tests in `crates/candela-daemon/src/web/tests/` call the router directly, without a network. Look at a small one
before you write your own.

- `TestApp::call` sends a request from this PC, and `TestApp::lan_call` sends one from another computer that is paired.
- A request without an address counts as coming from another computer and gets a 401 or 403. If you call the router
  yourself, add an address with `super::peer(&mut req, super::LOOPBACK)`.
- In the tests, every program on this PC gets in, as with `--open-local-api`. If you want to test the token, set one
  with `state.local_token.require(..)`, as in `security.rs`.
- If you add a route that changes something on the system, test that other computers can't use it.
- Don't let a test listen on a real network address.

### Settings

One test loads settings files from older versions and fails if you add a field without a default. If you change what a
field means, write a migration in `config/lenient.rs` and a test that loads the old file.

### The web page

```sh
npm --prefix web ci               # once
npm --prefix web run check        # ESLint, types, and the tests without a browser
npm --prefix web run test:browser # the pages in a headless Chromium
```

`web/test/*.test.js` tests the functions in `web/js/lib/` and a few rules for the whole interface: all texts go through
the translations, every page is registered, and colours come from the theme.

`web/test/browser/` opens the real pages with a pretend service. A test fails if there's an error in the console or a
request nobody expected, so each one provides the answers it needs, as a function of the request where that helps
(`reply(409, {...})`). Some answers are shared with tests in Rust so that both sides agree. They're in
`web/test/fixtures/`, and the tests that write them make them anew if you run them with `UPDATE_GOLDEN=1`.

The browser tests don't download anything. They look for playwright-core in `CANDELA_PLAYWRIGHT`, in the npm packages
and in npx's cache, and for Chromium in `CANDELA_CHROMIUM` or `~/.cache/ms-playwright`. If one of the two is missing,
the tests are skipped and tell you so. This gets both:

```sh
npx playwright-core@1.56.1 install --only-shell chromium
```

Please also look at the page yourself, because a test doesn't notice when something is ugly. Use the
[demo](fake-devices.md#the-demo), in light and dark, at widths of 390, 1280 and 1920 pixels.

## Speed

`npm --prefix web run bench:start` measures how long the interface takes to start and to open each page for the first
time, and compares that with earlier versions. `bench:pages -- --url=http://127.0.0.1:7871` measures what each page
costs while you only look at it, and needs a running service (`--demo --no-hid`). To compare two versions, run a service
for each on the same computer. `git archive <commit> web` gives you the older web interface.

`bench:service` measures the processor time and memory the service uses on Linux. There are also `bench:sensors`,
`bench:graphs` and `bench:appearance`.

## Files and network data

Code that reads files or network data is also tested with random input (proptest), for example in
`crates/candela-games/tests/props.rs`. No input may make it panic or use more and more memory. For the same code there
are cargo-fuzz targets in `fuzz/`, which need a nightly Rust:

```sh
cargo install cargo-fuzz         # once
cargo +nightly fuzz run pcapng_file
```

Without a nightly Rust, `cargo check --manifest-path fuzz/Cargo.toml` at least tells you whether the targets build.

## These docs

Tests compare some pages with the code, so that they don't get out of date:

| Page | Test |
|---|---|
| Adapter reference | `cargo test -p candela-games docs_tests` checks that every field is there, the limits are right and the examples load |
| Fans, strips and renamed devices | `cargo test -p candela-core documentation` and `-p candela-drivers documentation` |
| Linux permissions | `cargo test -p candela-daemon udev` checks that every USB id has its rule |
| Supported devices | `scripts/docs-devices.py --candela target/debug/candela --check`. Without `--check` it writes the lists |
| All of `docs/` | `python3 scripts/check-docs.py` checks links, headings, the table of contents, lengths, JSON examples and every `docs/….md` the code mentions |

If you add a page, add it to [`docs/SUMMARY.md`](../SUMMARY.md) too. The check reminds you if you forget.

`node site/build.mjs` builds Candela's website with all these pages into `dist/www`, and `node site/serve.mjs` shows it
while you write.

The pictures are taken in the demo by `node scripts/docs-pictures.mjs`. Don't take them yourself, because they would
show your own devices. The website's link preview, `site/static/preview.png`, is drawn by `node scripts/site-preview.mjs`
from the front page's devices; GitHub's social preview is the same file.

## CI

`.github/workflows/ci.yml` runs the tests on Linux and Windows, the Windows build on Linux, the checks of the web
interface and the docs, the browser tests, the Stream Deck plugin (`npm --prefix integrations/streamdeck run check`) and
cargo-deny, which looks at licences and known security problems. It runs for every pull request and every push to
`main`, and as part of the Release workflow. It takes a while, so run what you can before you send something. A pull
request can only be merged once the last job, **All checks**, is green.

GitHub's computers are sometimes slow, and a few tests wait for a thread or measure time. So when only a few tests fail,
they run once more on their own (`scripts/cargo-test.sh`, `scripts/browser-tests.sh`). If a test passes that time, the
run is green but shows a warning with its name. Please don't ignore those: the test needs more time, or the code has a
bug that only shows now and then.

Dependabot suggests updates for crates, actions, the web interface's tools and the Stream Deck plugin every week. To run
cargo-deny yourself, use `cargo deny --manifest-path Cargo.toml check`, and do the same for the two apps.
