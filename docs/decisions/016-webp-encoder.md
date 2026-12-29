# DEC-016 libwebp writes WebP files

WebP files are written with libwebp, which is built from source and linked statically.
PNG files are written in Rust.

**Why:** small files need lossy compression, and no encoder written in Rust offers it with comparable quality.

**Consequences:** building needs a C compiler.
macDraft's own code remains free of `unsafe`, but the binding to libwebp is not.
Only images drawn by macDraft reach the encoder; WebP files from packs are read by a decoder written in Rust.
