# REQ-016 Measure performance

The goals of the [roadmap](../spec/roadmap.md) can be checked on any computer.

```
macdraft map measure <map> --packs <folder> [--level N] [--size 2880,1800] [--json]
```

## Acceptance criteria

- The command measures the search for packs, opening the map, and a fixed sequence of moving and zooming.
- For each movement it shows the mean, the time that 95 % of the pictures keep, the longest time, and the share of pictures that are too slow for 60 per second.
- Textures arrive during the measurement, as they do in the app.
- The time of a picture includes the work of the graphics card, but not the wait for the screen.
- The menu command "Show Performance" shows the opening time and the times of the last two seconds in the status bar.
  Without it nothing is measured.

Milestone: M4
