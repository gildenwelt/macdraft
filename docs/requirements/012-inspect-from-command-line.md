# REQ-012 Inspect maps and packs on the command line

The tool `macdraft` shows what maps and packs contain, without a graphical interface.
It serves tests, diagnosis and checks of whole collections.

| Command | Output |
|---|---|
| `macdraft map info <map> [--packs <folder>]` | Levels, elements, used packs, missing textures, problems in the file |
| `macdraft map check <map>` | Whether the map would be written back unchanged |
| `macdraft pack info <pack>` | Description, number of textures per category, problems |
| `macdraft pack list <folder>` | All packs in the folder and its subfolders, conflicts, damaged files |

## Acceptance criteria

- No command changes a file.
- `--json` prints the same information as JSON.
- The exit code is 0 without findings, 1 if problems were found and 2 if the file cannot be read.
- `--packs` can be given more than once.
  Without it, missing textures are not checked, and the output says so.
- `map check` names the first line that differs and whether the content is still the same.

Milestone: M1
