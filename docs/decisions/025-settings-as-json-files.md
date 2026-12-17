# DEC-025 Settings are JSON files in `~/.config/macdraft`

The Rust code keeps all settings of the app in `$XDG_CONFIG_HOME/macdraft`, usually `~/.config/macdraft`.

- `settings.json`: pack folders, preferred packs, values of the export dialog.
- `maps.json`: how each map was left, by the path of its file.

Window positions and the list of recent files stay with macOS.

**Why:** the maintainer wants the settings in a known place where they can be read, copied and kept under version control.
Two files keep the settings free from the many changes of the second one.
JSON needs no further library.

**Consequences:** changes are written one second later, and at once when the app quits.
Only changed values are replaced in the file, so unknown ones and those edited by hand survive.
A damaged file is renamed to `….damaged.json` and reported, never overwritten.
A map that was moved or renamed counts as new.
Of more than 500 maps the ones changed last are kept.
Settings of earlier versions are taken over once from those of macOS.
