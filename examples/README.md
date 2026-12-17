# Examples

This folder contains various examples showing how to use the insim crates.
Each example is setup as its own crate so its dependencies are clear.

## Common prerequisites

- Start LFS before running InSim examples.
- Use `/insim 29999` in chat to enable InSim unless the example says otherwise.
- Run each example with `cargo run -- --help` to see its flags.

## Catalog

- `btn-clickid-mangled-mvp` - Minimal repro: update same ClickID from clickable to non-clickable.
- `codepage-decode` - Decode decimal bytes using LFS codepage translation, without connecting to LFS.
- `live-delta` - Live delta timing displayed with in-game buttons.
- `marquee` - Layout objects and AXM packet tooling experiments.
- `pth2svg` - Convert a LFS PTH file to an SVG.
- `simple-async` - Async TCP connection and basic packet loop.
- `simple-blocking` - Blocking TCP connection and basic packet loop.
- `simple-outgauge` - Basic outgauge usage.
- `simple-outsim` - Basic outsim usage.
- `ssg-manual` - Handle split TCP and UDP connection to LFS, manually, allowing you to receive Mci, Nlp, Outsim and Outgauge packets via UDP, and everything else via TCP.
- `strobe` - Toggle local vehicle lights in a sequence.

## kitcar

Examples built on `insim_extra::kitcar`. kitcar is for multiplayer servers, so host one first.

- `bomb` - A mini-game: hit checkpoints before your timer runs out.
- `kitcar-router-bot` - A chat bot built from handlers with `Router`.
- `kitcar-race-session` - Minimal `RaceSession` example: practice, qualifying, race, `!next`, and a top-right countdown bar.
- `kitcar-smoke` - A tour of a hand-written `Service`: commands, timers, a view and components.
