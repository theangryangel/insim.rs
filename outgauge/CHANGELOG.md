# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/theangryangel/insim.rs/compare/outgauge-v0.1.0...outgauge-v0.2.0) - 2026-12-30

### Added

- *(net)* [**breaking**] replace Framed with a runtime-agnostic Session, allowing for
- [**breaking**] insim v10 + Proper Object Handling + Updated PTH and new PIN file handling + other breaking changes ([#266](https://github.com/theangryangel/insim.rs/pull/266))
- *(kitcar)* a series of micro libraries for building mini-games ([#233](https://github.com/theangryangel/insim.rs/pull/233))

### Fixed

- make our usage of derived traits consistent and add must_use where it feels appropriate, fix LCL bug
- docs.rs deprecated flag fixes #391
- *(insim)* allow udpport to be explicitly set ([#340](https://github.com/theangryangel/insim.rs/pull/340))

### Other

- stop fighting Bytes, and follow best practise from prost, bincode, etc.
- after moving to prek, we now test *all* crates, not just the default ones
- *(insim,insim_core,outgauge)* Speeds normalised to human values were a mistake.
- use release-plz to automate releases, fixes #135
- Dog fooding: Prefabs and Clockwork Carnage "examples" ([#354](https://github.com/theangryangel/insim.rs/pull/354))
- performance and correctness fixes ([#302](https://github.com/theangryangel/insim.rs/pull/302))
