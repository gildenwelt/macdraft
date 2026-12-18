# DEC-040 The app is signed, notarized and shipped as a disk image

`make release` signs a copy of the app with a Developer ID, puts it into a disk image, signs the image, has Apple notarize it and staples the ticket to it.
`make sign`, `make dmg` and `make notarize` do the steps up to each of them.

**Why:** an app that is only signed ad hoc is turned away by Gatekeeper on any other Mac.
`make app` and `make run` stay as they are, so that working on macDraft needs no certificate.

**How:**

- One signature over the whole bundle is enough.
  Rust is linked statically into the executable and the bundle has no `Contents/Frameworks`, so nothing has to be signed on its own, and `--deep` is not used.
- A copy in `dist/release` is signed; `dist/macDraft.app` stays the development state.
  The copy is made anew on every run.
- The hardened runtime is on, without an entitlements file.
  macDraft neither compiles code at run time nor loads libraries or plug-ins; if that changes, this decision has to be revisited.
- The disk image is notarized, not the app: one submission, and the ticket sits on what moves to another computer.
  Next to the app the image has a link to `/Applications`.
- Notarization uses an App Store Connect API key, not an Apple ID with an app-specific password.
  The `.p8` file lies in `secrets/`, which Git ignores; `KEY_ID` and `ISSUER_ID` come from the environment.
  `make notarize` writes the keychain profile anew on every run and stops with a clear message if anything is missing.
  The Makefile knows only names and paths, and all of them can be overridden.
- The version comes from `Cargo.toml`, as before.

**Alternatives:** notarizing the app and building the image afterwards, which gives an app that is checked without a network but takes two submissions; a release from a CI, which would put the credentials somewhere else and is left for later.

**Consequences:** releases are made by hand on the Mac that builds them.
The app runs only on Apple silicon ([DEC-012](012-apple-silicon-macos-14.md)); on an Intel Mac the image does nothing.
Automatic updates and the Mac App Store are not decided.
