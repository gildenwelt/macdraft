# DEC-018 Unsafe code only in the bridge to Swift

The crate `macdraft-ffi` may contain `unsafe` code, in places that are marked one by one.
All other crates keep forbidding it.
At the moment there is one place: creating a drawing surface from the address of a `CAMetalLayer`.
The code that UniFFI generates is also in this crate.

**Why:** a window of the system can only be passed on as a pointer, there is no safe way.
A crate of its own keeps these places few and easy to find.

**Consequences:** the app must hold the layer until `detach` has returned.
`detach` waits until the drawing thread has released the window.
`macdraft-ffi` only translates; logic belongs into `macdraft-app`, where it can be tested.
