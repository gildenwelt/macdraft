# DEC-041 Building outlines are joined with i_overlay

Shapes are joined with the outlines of building floors, or cut out of them, by the crate `i_overlay` in version 4.

**Why:** the original joins and cuts outlines with a polygon library on whole numbers, with the non-zero rule.
Joining outlines with holes, outlines that touch and outlines that run over themselves correctly is a task of its own; writing it anew would cost much time and need many tests.
`i_overlay` works on whole numbers as well, is written in Rust only, has no dependencies outside its own family and is licensed under MIT or Apache 2.0 ([DEC-028](028-anti-capitalist-software-license.md)).
It also lies under the polygon operations of `geo`.

**How:**

- Points are cut to whole numbers before they are joined, as the original does.
- Areas come out counter-clockwise in the mathematical sense, which is clockwise on the screen with y pointing down, as in the maps of the original; holes the other way round.
  A test checks the direction.
- Collinear points are left out, as in the original.
- Version 4 is used because later versions need Rust 1.88, and macDraft promises 1.87.

**Alternatives:** the polygon operations of `geo`, which bring a large family of crates along; a binding to the C++ library of the original, which needs a C++ compiler and is not Rust.

**Consequences:** where both libraries could choose differently, for example the first point of an outline, macDraft may write other but equivalent outlines than the original.
The walls follow the outlines and are matched by their points, so this changes nothing that can be seen.
