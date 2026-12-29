# macDraft

macDraft is a native macOS application for battle maps.
It opens maps and asset packs in the formats of Dungeondraft, displays them, edits them with the tools of the original and exports them.

**Status:** version 0.2.0, all milestones up to M6 are done.
Maps are displayed with all their elements, and exported as PNG, WebP and JPEG, also as Universal VTT files for virtual tabletops.
Objects, paths, walls, doors and windows, terrain, buildings, caves, water, materials, patterns, roofs, lights and texts are drawn and changed with their own tools, with undo.
Objects are found in a library by words, pack and tag, scattered, and grouped into prefabs.
New maps get a size and can be rolled with the map wizard; maps can grow or shrink, and their levels are added, copied, ordered and deleted.
Asset packs are managed, missing textures are listed and can be replaced, and new packs are built from folders.
Maps are only written when you save, and the previous version stays next to the map as `.bak`.
The command line tool inspects maps and packs, exports maps and builds packs.
Caves, materials, water, lights and texts are drawn from analysed behaviour and have not been compared with the original.
Texts use the fonts installed on the computer; missing ones are replaced and listed.
See the [roadmap](docs/spec/roadmap.md).

## Goals

- Keep existing `.dungeondraft_map` and `.dungeondraft_pack` files usable on macOS.
- Version 1: display maps faithfully, export PNG and WebP.
- Version 2: edit maps and save them so that the original program can still open them.
- Version 3: the remaining tools of the original, Universal VTT export and building packs.

## Build

Rust 1.87 or later and a C compiler are required.
On Linux, export and renderer tests need a Vulkan driver; the software driver of Mesa is enough.

```
make build         # build everything
make test          # tests with synthetic data
make test-corpus MACDRAFT_CORPUS=<folder>   # tests with your own files in maps/ and packs/
make icons         # draw the icons again
make licenses      # list the licences again, after a change of dependencies
make sample-map    # write a synthetic map with all elements to dist/sample
target/release/macdraft map info <map> --packs <folder>
target/release/macdraft map export <map> --packs <folder> -o <image.png>
target/release/macdraft map export <map> --packs <folder> --vtt --format webp -o <file.dd2vtt>
target/release/macdraft map measure <map> --packs <folder>
target/release/macdraft pack create <folder> -o <file.dungeondraft_pack>
```

The app needs a Mac with Apple silicon, macOS 14 and Xcode:

```
make app           # build dist/macDraft.app
make run           # build and start it
```

To work on the app in Xcode, run `make framework` once and open `platforms/macos/Package.swift`.

### Release

A release is a signed and notarized disk image, `dist/release/macDraft-<version>.dmg` ([DEC-040](docs/decisions/040-the-app-is-signed-notarized-and-shipped-as-a-disk-image.md)).
It needs, once:

- a "Developer ID Application" certificate in the keychain;
- an API key from App Store Connect, its `.p8` file as `secrets/AuthKey_<KEY_ID>.p8`;
- `KEY_ID` and `ISSUER_ID` of that key in the environment.

```
make sign          # sign a copy of the app in dist/release
make dmg           # and put it into a signed disk image
make release       # and have the image notarized
```

`SIGN_IDENTITY` and `NOTARY_PROFILE` can be given to make if the defaults do not fit.

`make help` lists all targets.
Changes are listed in the [changelog](CHANGELOG.md).

Settings lie in `~/.config/macdraft`.

## Structure

| Path | Content |
|---|---|
| `crates/macdraft-core/` | Map format, packs, reports, geometry, scene |
| `crates/macdraft-render/` | Renderer and image export |
| `crates/macdraft-app/` | Sessions for the app, command line tool |
| `crates/macdraft-ffi/` | Interface between Rust and Swift |
| `crates/macdraft-fixtures/` | Synthetic test data |
| `platforms/macos/` | The macOS app |
| `docs/spec/` | [Overview](docs/spec/overview.md), [architecture](docs/spec/architecture.md), [map format](docs/spec/map-format.md), [pack format](docs/spec/pack-format.md), [Universal VTT format](docs/spec/vtt-format.md), [map wizard](docs/spec/map-wizard.md), [rendering](docs/spec/rendering.md), [roadmap](docs/spec/roadmap.md), [open questions](docs/spec/open-questions.md) |
| `docs/requirements/` | What the application must do |
| `docs/decisions/` | Why it is built this way |

## Legal

macDraft is an independent project, not affiliated with or endorsed by the makers of Dungeondraft.
Dungeondraft is a trademark of its owner and is named here only to describe compatibility.
macDraft contains no code, shaders or artwork of the original.
macDraft itself is under the [Anti-Capitalist Software License 1.4](LICENSE.md), see [DEC-028](docs/decisions/028-anti-capitalist-software-license.md).
The libraries it uses keep their own licences, which are listed in the "About macDraft" window.
Users supply their own asset packs and are responsible for the licences of those packs.
