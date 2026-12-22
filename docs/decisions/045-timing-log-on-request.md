# DEC-045 A timing log on request

macDraft can write where its time goes into a log file, but only when it is started with the environment variable `MACDRAFT_TIMING=1`.

**Why:** the slowness of the library after the patterns could not be found on Linux, where the Swift code does not run.
A guess at the cause, previews held up by too many threads, made it worse.
Only a measurement on the Mac showed that switching to the patterns blocked the main thread for 1.8 s.
The cause was a SwiftUI slider with a step of 0.1 over 360 degrees: on macOS it becomes a slider with one tick mark per step, 3,601 of them.

**How:**

- `Timing` in the app writes lines with milliseconds since the start to `~/Library/Logs/macDraft/timing.log`.
- A thread of its own asks the main thread every 20 ms to answer and notes when that takes more than 50 ms.
- Measured are the switch of kinds in the library, the lists of textures, the first tile shown and each preview with its waiting time.
- The log holds kinds, counts and times, no paths or names of packs.
- Without the variable, every call returns at once.

**Alternatives:**

- Instruments, which needs Xcode and a person who knows it.
- Removing the measurement after each search, which loses it for the next one.

**Consequences:** sliders in the app have no step; their bindings round instead.
A list of textures waits 200 ms only while the search text is typed, not when the kind or a filter changes.
