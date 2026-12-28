# DEC-052 JPEG without transparency

JPEG files are written with the encoder of the `image` crate that macDraft already uses, and transparent pixels become black.

**Why:** JPEG holds no alpha channel.
As far as its behaviour shows, the original hands its image to an encoder that ignores the alpha, so that transparent parts become black there, too.
Maps are opaque nearly everywhere; black is what both programs show where they are not.
The encoder of the `image` crate is written in Rust, needs no new dependency (DEC-028) and writes a JFIF header, which tabletop importers look for.

**How:**

- The rows are collected like those of a WebP image, each colour multiplied by its alpha, and encoded at the quality of the sheet.
- The quality setting is shared with WebP, as in the original.

**Alternatives:**

- A white background: it would differ from the original and from the PNG on a dark page.
- A faster encoder in C: a new dependency for an export that is not slower than WebP now.

**Consequences:** a map with transparent parts looks different as JPEG than as PNG; the requirement says so.
