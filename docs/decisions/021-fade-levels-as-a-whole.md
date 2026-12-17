# DEC-021 Levels fade as a whole, with one setting for window and export

Two levels are drawn into pictures of their own and then put together.
The opacity applies to the finished picture of the upper level, not to its single elements.
The original makes every element transparent, so that elements of the same level shine through each other.

Level below, brightness, blur, opacity and filter are one setting.
The window shows it and the export starts with it.
The original has separate settings for comparing levels and for the export.

**Why:** a table on a floor should hide the floor, and only the other level should shine through.
With one setting the window is the preview of the export, and both use the same code (DEC-002).

**Consequences:** exports with less than 100 % opacity differ from those of the original where elements overlap.
Without a second level and without a filter the picture is drawn directly, as before.
Otherwise four more pictures of the size of the window or tile are needed on the graphics card.
The choice is kept while the map is open and is not saved, because version 1 never writes maps (DEC-011).
