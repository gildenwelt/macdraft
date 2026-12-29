# REQ-047 Tools in the toolbar

The tools that decide what the sidebar shows are chosen in the toolbar, not in the sidebar.

## Acceptance criteria

- One toolbar button, Sidebar, shows and hides the sidebar.
  It replaces the buttons Library and Selection.
- While the sidebar is shown, the tools follow that button, separated from it by a vertical line and on a background of their own; while it is hidden, they are hidden too.
- The toolbar has four groups with space between them: Undo and Redo; Level, Level Underneath, Grid and Light; Export; Sidebar with the tools.
- The tools are Selection, which shows and changes what is chosen ([REQ-018](018-edit-objects.md)), and the kinds of the library ([REQ-020](020-insert-objects.md)), from Objects to Trace Image.
  Each has a symbol, and its name as tooltip.
- The tool shown in the sidebar is marked; a click on another tool shows it.
- The sidebar no longer has symbols for the kinds; the name of the shown kind stays at its top.
- The list of missing textures, the map wizard and the map settings still open in the sidebar; then no tool is marked.
- The sidebar button shows the tool used last; a new window opens with the sidebar and tool used last.
- The View menu has Sidebar and Selection Tool, with the keys of Library and Show Selection before.
