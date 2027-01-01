# Releasing

This page is for whoever publishes a version. We build, test and publish on a Linux PC with the scripts in `scripts/`.
The GitHub workflows can do the same, but you have to start them by hand. Pushing a tag doesn't start anything.

```sh
# 1. version and notes, in a pull request; then on the merged main:
# 2. tests
sh scripts/test-all.sh
npm --prefix web run check
# 3. macOS packages (needs GitHub's Mac)
gh workflow run macos.yml --ref main
scripts/fetch-macos.sh main
# 4. build, sign, publish
scripts/package-release.sh
scripts/sign-release.sh
scripts/publish-release.sh
```

## 1. Prepare

1. Set the version in `Cargo.toml` under `[workspace.package]`. A version like `0.3.0-beta.1` becomes a pre-release,
   which only people on the **Beta** channel get.
2. Run `cargo update --workspace` to update the lock file, for the two apps too.
3. Renew the [WebView2 installer](#pinned-installers).
4. Write `docs/releases/v<version>.md`. Say in plain words what's new for the users, and what hasn't been tested.
5. If what the audio plugin does changed (`crates/candela-apo`, `crates/candela-micfx`), raise `PLUGIN_LEVEL` and its
   mark in `crates/candela-apo/src/ids.rs`, and write the new level and the hash the test prints into
   `crates/candela-apo/plugin-level`. Only then do the devices get the new plugin: Setup renews it, and the Audio page
   offers **Renew**. The test fails when those sources changed and nobody looked at the level.
6. Send all of it as a pull request and merge it once the tests at GitHub have passed. Nobody can push to `main`
   directly, not even the owner. Then check out the new `main`, because the packages have to be built from that commit.

## 2. Test

| What | Command |
|---|---|
| Tests and clippy for all workspaces | `sh scripts/test-all.sh` |
| The web interface | `npm --prefix web run check` and `test:browser` |
| Windows code | Clippy [for Windows](building.md#windows-from-linux) |
| Docs | `python3 scripts/check-docs.py` |
| Licences and security problems | `cargo deny --locked check` in `.`, `app/candela-app` and `app/candela-setup` |

Some tests only run on Windows. Before you publish a stable release, install it over the old version on a Windows PC and
check that the devices come up.

## 3. macOS

The macOS packages can only be built on a Mac, so one at GitHub does that. It takes 20 to 30 minutes. Wait for it with
`gh run watch`, then run `scripts/fetch-macos.sh main` to put the packages into `dist/macos/`. If you skip this step,
the release just has no macOS packages.

## 4. Build, sign, publish

`package-release.sh` puts everything into `dist/release/`:

| File | What it is |
|---|---|
| `Candela-Setup.exe` | The Windows installer |
| `candela-windows-x64.zip` | The same as a package, which updates use |
| `candela-linux-x64.zip` | Linux |
| `candela-macos-arm64.zip`, `candela-macos-x64.zip` | macOS |
| `SHA256SUMS`, `SHA256SUMS.minisig` | Checksums and their signature |

`publish-release.sh` makes the release and the tag on GitHub and uploads the files. After that, nobody can change the
files or move the tag. If something is wrong with a release, publish a new version.

The Linux programs are built on a new system, but they have to start with glibc 2.35, as the guide promises.
`scripts/check-glibc.py` looks at what they ask for. Rust's library only tries two newer functions, so the script takes
their version out of the programs, and it stops the release if anything else wants more than 2.35.

`package-release.sh` stops if there are uncommitted changes, and it remembers which commit it built. The other two stop
if you've checked out another commit since then or if a checksum is wrong, and `publish-release.sh` also stops if the
tag already belongs to another commit. You can get past the checks of the commit with an `--allow-…` option, but think
twice before you use one.

All cargo commands use `--locked`, so a release has exactly the versions from the lock files. The programs don't contain
paths from your PC.

You can also start the Release workflow on GitHub. It runs the tests, or uses a run of the same commit that has passed,
and builds the macOS packages at the same time. It doesn't publish if a test fails, and it never changes a release
that's already there.

## Signatures

### Checksums (minisign)

Candela only installs an update if its `SHA256SUMS` is signed with our key. Even somebody who gets into the GitHub
account can't send out a program that way.

`scripts/make-signing-key.sh` makes the pair of keys, outside of the repository.

- The public key is `crates/candela-daemon/release-signing.pub`. If that file is empty when you build, Candela only
  checks the checksum and says so in Settings.
- `sign-release.sh` gets the path of the secret key from `MINISIGN_SECRET_KEY_FILE`. The key is never in the repository
  or at GitHub.
- `crates/candela-daemon/release-signing-spare.pub` belongs to a second pair of keys, and Candela accepts its signature
  as well. Its secret key signs nothing and is kept offline, in another place than the first one. If the first key gets
  lost or stolen, sign the next release with the second one, and put a new pair in place of the first in that release.
  Without a second key, installed versions would refuse all further updates, and everybody would have to run the new
  installer by hand. Versions up to 0.3.1-beta.1 only know the first one.
- To make a new pair, give the script a folder: `scripts/make-signing-key.sh ~/candela-spare`. Then copy its
  `release-signing.pub` over the public key it replaces.
- The Release workflow would need the key as the secret `MINISIGN_SECRET_KEY`. We don't store it there, so the workflow
  stops at the signing step.
- Candela can only check Ed25519 keys, which start with `RW`. rsign2 0.7 makes another kind if you don't use `-E`. The
  script that makes the key takes care of that and refuses all other keys.

### Going back to older versions

Users can go back to any signed release down to `OLDEST` in `crates/candela-daemon/src/update/versions.rs`. Check two
things there for every release:

- If you fixed a serious bug, add it to `PROBLEMS` with the versions that have it, and its text to
  `web/js/pages/settings/update-versions.js`. Candela then warns people before they go back to one of those versions.
- If you fixed a security hole, raise `OLDEST` to the first version without it. A warning isn't enough in that case,
  because another program could ask for the old version as well.

### Windows programs (Authenticode)

We don't have a certificate, so Windows warns about an unknown publisher at the first start. With a certificate, the
programs are signed while they're built:

```sh
CANDELA_SIGN_PFX=candela.pfx CANDELA_SIGN_PASSWORD=… scripts/package-release.sh
```

In the workflow, the secrets are called `AUTHENTICODE_PFX` (base64) and `AUTHENTICODE_PASSWORD`. Cargo runs the build
scripts of every crate, so the build is split into stages (`package-release.sh --stage …`), and only the signing steps
between them see the secrets. All of it still runs on the same machine, though, so move the signing into its own jobs
before you store a certificate that matters.

New certificates keep their key in hardware or in the cloud. To use one, `scripts/authenticode-sign.sh` has to call the
tool of the company the certificate is from. The signatures get a time stamp and stay valid after the certificate has
expired.

## How an update gets installed

Read this before you change anything about how updates work. A mistake here reaches everybody, and you can't fix it with
an update.

1. Candela downloads the package and compares its SHA-256 with the signed `SHA256SUMS`.
2. It starts the new program once and asks for its version. If that doesn't work, the update isn't installed.
3. It writes a journal, renames the old files to `.old` and puts the new ones in their place. If this gets interrupted,
   Candela undoes it at the next start.
4. The new version has 60 seconds to read its settings, open its port and answer a request.
5. If that works, the old files are deleted. If not, they're put back, and Candela doesn't try this version again by
   itself.

On Windows, the old program stays for a moment. It waits until the old service has ended, starts the new one and watches
it. On Linux and macOS, the new version takes over the same process, so systemd doesn't notice a difference.

`candela update --install` and **Install with administrator rights** skip the 60-second trial, because the next service
may not have the rights to put the old files back.

The code is in `crates/candela-daemon/src/update.rs` and the folder `update/`.

## Pinned installers

Under **Settings › This PC**, people can install PawnIO and Microsoft's WebView2 with the makers' own installers.
Candela only runs the exact files listed in `crates/candela-daemon/src/system/installers.txt`, with their version, size,
SHA-256 and address.

To renew one:

1. Download it from the maker. PawnIO is on [GitHub](https://github.com/namazso/PawnIO.Setup/releases). For WebView2,
   use the address behind `https://go.microsoft.com/fwlink/p/?LinkId=2124703`, which `curl -sI` shows you.
2. Write down the size and the SHA-256.
3. Run `Get-AuthenticodeSignature` on Windows. It has to say `Valid` and name the signer from `system/official.rs`. If
   it names somebody else, find out why first.
4. Run it once on a test PC.
5. Add the new line above the old one.

Microsoft removes old WebView2 addresses after about a year, so do this for every release.

## Code from others

- [THIRD-PARTY-NOTICES.md](../../THIRD-PARTY-NOTICES.md) lists the code we ported and the files we bundle.
- `scripts/third-party-licenses.py` makes the `THIRD-PARTY-LICENSES.txt` in every package. It has the licences of all
  crates, of Rust's standard library and of the MinGW-w64 runtime (`scripts/licences/`).
- The Windows package includes the source of the PawnIO modules and of the patcher below, because their licences require
  it.
- The patcher for one ASUS screen (`x870e-lcd-patcher.exe`) is under the GPL. It's a separate program that we build
  unchanged from a fixed commit. If you want a newer commit, read the notes in `scripts/x870e-patcher.sh` and compare
  the SHA-256 of its output with `PATCHER_OUTPUT_SHA256` in `candela-lcd`, because Candela accepts no other output.
