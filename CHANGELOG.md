# Changelog

## [0.2.0](https://github.com/DamirLut/just-texture-packer/compare/just-texture-packer-v0.1.0...just-texture-packer-v0.2.0) (2026-12-27)


### Features

* a click on a sprite points the tree at its row, folded folders stay folded ([b13b0db](https://github.com/DamirLut/just-texture-packer/commit/b13b0db65058f8e59b5d0660ddfc63c3c593c2a3))
* a folder without a config is offered one; config edits save as they happen ([09b42c0](https://github.com/DamirLut/just-texture-packer/commit/09b42c0f9f72390aef6bd1958ddd8a29acba4566))
* dropping copies into the folder; the config folds into sections; the status bar copies itself ([7821bff](https://github.com/DamirLut/just-texture-packer/commit/7821bff523262fadb68077220bdb3113cae62aff))
* folders highlight in the tree; the hover card follows the sprite and shows the real source image ([5449a01](https://github.com/DamirLut/just-texture-packer/commit/5449a01021f913b2e3f5838b75fc23ff5f0c81c3))
* inputs in the config pack folders and files next to the input folder ([d0d98e4](https://github.com/DamirLut/just-texture-packer/commit/d0d98e4d38a4d0699849b13bed8f0da36da55b32))
* jtp-gui, a desktop app on Raven ([d0b4282](https://github.com/DamirLut/just-texture-packer/commit/d0b4282952bb40aa93085a62a3ac44ca2599feab))
* the config form without the TexturePacker captions, sections padded ([bcac050](https://github.com/DamirLut/just-texture-packer/commit/bcac050c0e6f357cc3957850a067768c95292a28))
* the tree context menu — new folder, rename, duplicate, copy, paste, delete ([27babcc](https://github.com/DamirLut/just-texture-packer/commit/27babcceae8eb1437984a9e6b6b92fec84cb2894))
* the tree selection is multiple; a preview click survives and the empty page clears ([b081fe4](https://github.com/DamirLut/just-texture-packer/commit/b081fe4d4b9a9cb0e4f2a18b2526eb8fbf9ba7ff))


### Bug Fixes

* a frame knows its file; a pinned frame and a pan that keeps going ([47fcb72](https://github.com/DamirLut/just-texture-packer/commit/47fcb72f2e09ea9052878d670672fb5754c276c5))
* a numbered file outlines its own frame; a preview click survives pointer jitter ([2af2a6d](https://github.com/DamirLut/just-texture-packer/commit/2af2a6dc6b51aa67a1599386e658c4a1ed3120b3))
* a preview click is only a press that never panned; moves leave the selection alone ([a0cb4aa](https://github.com/DamirLut/just-texture-packer/commit/a0cb4aac1da5f9c689986b93d3b24af0b4d7f4de))
* a selected file outlines its own frames again ([7522490](https://github.com/DamirLut/just-texture-packer/commit/7522490299b6a40bb6a25eb3d9d36c2af0116b9e))
* a zoomed page cannot paint over the widgets around the preview ([d45244e](https://github.com/DamirLut/just-texture-packer/commit/d45244e18dddb5668ca9e47e76e8bb983685e5cc))
* fetch-raven unpacks the windows zip with 7-Zip when unzip is absent ([c60a220](https://github.com/DamirLut/just-texture-packer/commit/c60a220e445728ed5a9616659a95c22de473b3c2))
* keep only the as_chunks_mut change; the decoder input refactor leaked in from work in progress ([a2833cb](https://github.com/DamirLut/just-texture-packer/commit/a2833cb8dab71476251d3ad569f1cd21419b6b2d))
* the GUI on Windows links the system libs the prebuilt Raven uses ([a8e4c7a](https://github.com/DamirLut/just-texture-packer/commit/a8e4c7a54dc162ac964854571ec42000dbc4a42c))
* the GUI on Windows links WinHTTP, which the prebuilt Raven uses ([2dca259](https://github.com/DamirLut/just-texture-packer/commit/2dca25906fa3353c306f93a5ab6ef2d4065219ab))
* the out directory label speaks in forward slashes on Windows too ([00c0d31](https://github.com/DamirLut/just-texture-packer/commit/00c0d311209895c687c36fa7ec1f853e9267b636))
* the pan follows the finger, and hovering a trimmed sprite cannot abort ([a2b2d7c](https://github.com/DamirLut/just-texture-packer/commit/a2b2d7c215bb442ace27e898035564dbbce3c2c8))
* the PixiJS version picker writes a number, not a string ([1237129](https://github.com/DamirLut/just-texture-packer/commit/1237129c0ee666415f9e2e86e7ad2ab2e0e5bd06))
* use as_chunks_mut for the new clippy chunks_exact_to_as_chunks lint ([2b2be74](https://github.com/DamirLut/just-texture-packer/commit/2b2be748e2e7a53aa9dbf1bf475e676970851052))
* use as_chunks_mut for the new clippy chunks_exact_to_as_chunks lint ([ac15946](https://github.com/DamirLut/just-texture-packer/commit/ac15946a756f5f9e587618c4af7c27cb1ad14f38))

## 0.1.0 (2026-12-26)


### ⚠ BREAKING CHANGES

* rewrite the packer in Rust

### Features

* curl-based install scripts ([5b7d7c4](https://github.com/DamirLut/just-texture-packer/commit/5b7d7c4ad12bed715acb7d3780def19878724ebb))
* initial project ([8c5ced6](https://github.com/DamirLut/just-texture-packer/commit/8c5ced651a2a9aa3879e841dd756565d10115509))
* npm wrapper packages for global install ([f944c6c](https://github.com/DamirLut/just-texture-packer/commit/f944c6ce47bb9a5f020b3df0b4b9d2c45a888848))
* rewrite the packer in Rust ([90da015](https://github.com/DamirLut/just-texture-packer/commit/90da01579512793fa7c2639757f8f8696b0978cb))
* upgrade to bun 1.5.0 ([cf16f4b](https://github.com/DamirLut/just-texture-packer/commit/cf16f4bd74fcd4c64b2819e3477355a2c8ac0d9b))


### Bug Fixes

* **security:** bump Bun to 1.4.5 ([b1587e9](https://github.com/DamirLut/just-texture-packer/commit/b1587e985a465e4575f43b4a2932cebbeb7713ff))
