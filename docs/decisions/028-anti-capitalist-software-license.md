# DEC-028 macDraft is under the Anti-Capitalist Software License

The code of macDraft is under the [Anti-Capitalist Software License 1.4](../../LICENSE.md).

**Why:** the maintainer wants individuals, non-profit organisations, educational institutions and cooperatives to use macDraft freely, but not companies that work for the profit of their owners.

**Compatibility:** the libraries keep their own licences.

- Permissive licences such as MIT, Apache-2.0, BSD, Zlib and ISC only ask for their texts, which are part of the app.
- MPL-2.0 applies to the files of the library itself, here UniFFI.
  It allows a larger work under another licence.
  The files are used without changes, and the list of licences names their source.
- GPL and AGPL do not allow the additional restrictions on users, so such libraries cannot be used.

**Consequences:** this is no open source licence as defined by the Open Source Initiative, because it restricts who may use the software.
Projects under the GPL cannot take over code from macDraft.
A test fails if a library has no licence from the list that was checked.
