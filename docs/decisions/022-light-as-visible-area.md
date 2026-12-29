# DEC-022 Shadows follow from the visible area of a light

For every light the area that it reaches is calculated as a polygon when the scene is built.
Only this polygon is drawn into a picture of all lights.
The picture of the level is then multiplied by it.

Outlines of objects that block light come from the opacity of their image, with a threshold of one half.

**Why:** shadow edges are exact at every zoom and every PPI, and tiles of an export fit together.
Shadow maps have a fixed resolution and show steps in large exports.
Zooming and panning cost nothing extra, because the polygons stay the same.

**Consequences:** shadow edges are sharp.
Maps without lights and with white ambient light take the same path as before and look the same bit by bit.
Maps with lights need one more picture with 16 bits per channel, so that several lights can add up to more than full brightness.
Number of lights and edges are limited.
A light beyond a limit shines without shadows or is left out, and is reported (REQ-011).
