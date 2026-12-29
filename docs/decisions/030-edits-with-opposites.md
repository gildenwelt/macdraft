# DEC-030 An edit is a list of changed values with the old ones

An edit names the places in the document that change, with the value before and after.
Its opposite follows by exchanging the two.
After an edit the affected elements are read again from the document.
The list of steps is kept in Rust; the system only knows how many there are.

**Why:** taking something back must lead to the same bytes as before (DEC-003).
With stored values this is certain, with calculations such as turning back it is not, because numbers are rounded to six digits.
Reading again makes sure that the window shows what will be in the file.

**Consequences:** objects are addressed by their place in the list, because ids may be missing or used twice.
An edit only fits the state it was made for; otherwise it is refused and nothing changes.
While the pointer moves something, only a copy for the picture changes, and the edit is made at the end.
New tools only have to build edits and get undo for free.
