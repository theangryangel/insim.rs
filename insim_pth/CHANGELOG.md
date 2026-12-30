# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [4.0.0](https://github.com/theangryangel/insim.rs/compare/insim_pth-v3.1.0...insim_pth-v4.0.0) - 2026-12-30

### Added

- [**breaking**] insim v10 + Proper Object Handling + Updated PTH and new PIN file handling + other breaking changes ([#266](https://github.com/theangryangel/insim.rs/pull/266))
- *(kitcar)* a series of micro libraries for building mini-games ([#233](https://github.com/theangryangel/insim.rs/pull/233))

### Fixed

- make our usage of derived traits consistent and add must_use where it feels appropriate, fix LCL bug
- docs.rs deprecated flag fixes #391
- *(pth2svg)* fix up pth2svg to match the in-game display by flipping the y axis and execute linting
- *(pth)* refactor track limit computation

### Other

- stop fighting Bytes, and follow best practise from prost, bincode, etc.
- after moving to prek, we now test *all* crates, not just the default ones
- use release-plz to automate releases, fixes #135
- Dog fooding: Prefabs and Clockwork Carnage "examples" ([#354](https://github.com/theangryangel/insim.rs/pull/354))
- [**breaking**] clockwork-carnage insim checkpoint edition
