# Protocols and the clean room

Before anybody writes a driver, somebody writes down how the device talks, and the driver is built from this
description. The descriptions for Candela's own drivers are working notes and aren't published. Comments in the code
still name them (`docs/protocols/…`).

## Why we do it like this

Other open source projects have already found out how most of these devices work. But most of those projects use the
GPL, and Candela uses the Apache License 2.0, so we can't take their code. Translating it to Rust doesn't change that,
because a translation is still a copy.

What we can use are the facts. That a cooler answers `12 20` with its version is a fact, no matter who found it out. So
two people share the work:

```text
 other projects,        reader        description         builder        driver
 vendor papers,   ───────────────▶     facts only      ───────────────▶   crates/
 captures
```

The reader looks at the other project's code and writes the description, but no code. The builder writes the driver from
the description and never looks at the other project. This is called a clean room.

Candela hasn't always done it like this. Its first drivers, for example those for RAM and ASUS graphics cards, Corsair's
hubs, Lian Li's SL-INF hub, Keychron keyboards and ROG mice, were written after reading GPL projects to learn how the
devices talk. The files say so at the top. We compared them with those projects later and rewrote what was too close.

It's more work this way, but the driver gets better too. If you have to write down when a device saves something and how
long it needs, you notice the dangerous parts before you send anything.

## What you can use

| Source | Copy code? | Use facts? |
|---|---|---|
| Projects under MIT, BSD, Apache-2.0 or zlib | Yes. Name the project, the file and the licence at the top of your file and in [THIRD-PARTY-NOTICES.md](../../../THIRD-PARTY-NOTICES.md) | Yes |
| MPL-2.0 | Yes, but the file you put it in stays under the MPL | Yes |
| GPL, LGPL, AGPL, such as OpenRGB, liquidctl, OpenLinkHub, OpenRazer or Solaar | No | Yes, if somebody else builds the driver |
| Projects without a licence | No, because nobody gave permission | Yes, if somebody else builds the driver |
| The maker's public papers and SDK headers | Depends on their licence | Yes |
| Captures of the maker's app | There's no code in them | Yes, and there's no better source |
| The maker's app, taken apart | No | Open an issue first |

If you're not sure about a source, ask in an issue before you write code. It's hard to prove afterwards that you didn't
copy anything.

## Do you need the clean room?

You don't need it if you own the device and record captures yourself, or if you port code from an MIT project. Then you
can do everything on your own, but write a description anyway, because the tests are made from it.

If you've read a GPL project's driver for the device, you're the reader. Write the description, let somebody else build
the driver, and mention this in the pull request. If you haven't read any, you can be the builder. In that case really
don't look, not even to check one thing.

## How it goes

1. Clone the other projects somewhere outside this repository and write down their commits.
2. Write the description. Only facts go into it.
3. Compare it with the other projects. If a sentence, a name or a string is the same by accident, write it in your own
   words.
4. Delete the clones, open a **Device request** and attach the description.
5. The builder writes the driver from the description and Candela's own code. If something is unclear, the builder asks
   in the issue, and the reader answers with facts only.
6. Before we merge the driver, we compare it with the other projects too, at the commits you wrote down.

## What belongs in a description

The description needs:

- your sources, with their licences and commits
- the USB ids, the interface, the usage page and how to tell variants apart
- every message Candela sends, byte by byte, with the answer, and whether the device keeps it without power
- the order of things: opening, a frame, giving the device back, and what happens if Candela crashes in between
- pauses, the highest frame rate and the keepalive, if there is one
- the LEDs: how many, in which order, where
- what must never be sent, because the builder makes a test out of it
- golden packets, which are complete messages with known values that the tests compare with
- what you don't know, and what is only a guess

Leave out code and pseudocode, names of functions or variables from the source, and its sentences and comments, even if
you translate them.

A description doesn't prove that the protocol is right. Only a test on the real device does, and until then the driver
stays experimental.
