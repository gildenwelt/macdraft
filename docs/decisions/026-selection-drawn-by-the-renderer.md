# DEC-026 The renderer draws the selection frame

While a part of the map is being chosen, the renderer darkens the rest and draws the frame, as the last step of a picture for a window.

**Why:** the map is drawn on a thread of its own.
A frame drawn by SwiftUI would lag behind while the map moves.

**Consequences:** exports use another path and can never contain the frame.
Frames and handles of selected objects (REQ-018) are drawn in the same way.
