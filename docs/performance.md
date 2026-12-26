# Performance

Measured on one laptop: Windows 11, Core i5 of the 11th generation with 8 logical processors, 144 Hz screen, plugged
in, with about 280 processes. Release builds. Another computer gives other numbers, so compare only what was
measured on the same one. Processor time is in percent of the whole machine. 1 MB is 1,000,000 bytes.

A goal that was missed is marked as missed.

Measured on 2026-12-26 at commit `bb8f603`. Other programs kept the machine about 11 % busy meanwhile.

| | Goal | Measured | |
| --- | --- | --- | --- |
| Private memory over 2 minutes | 50 MB | median 21.7 MB, at most 22.6 MB | met |
| Start until the list is there, 10 runs | 300 ms | median 515 ms, the first 2,072 ms, the others 497 to 538 ms | **missed** |
| Longest frame while scrolling | 50 ms | 8.1 ms; 8.5 ms with a source that hangs | met |
| Sorting and grouping 5,000 processes, 99 of 100 | 2 ms | 1.97 ms or less; the slowest single one 2.2 ms | met |
| Network connections | 0 | 0 | met |

Processor time, counted in two ways. The clock ticks of Windows are coarse for a window that rests, so the cycles are
the better number, and they decide here whether a goal is met.

| | Goal | From cycles | From clock ticks | |
| --- | --- | --- | --- | --- |
| Reading every 2 seconds, 2 minutes | | 0.303 % | 0.125 % | |
| Reading every second, 30 seconds | 0.3 % | 0.406 % | 0.235 % | **missed** |
| Behind another window, 30 seconds | | 0.381 % | 0.176 % | |
| Minimised, 30 seconds | 0.02 % | 0.337 % | 0.176 % | **missed** |
| Paused, 30 seconds | 0.02 % | 0.195 % | 0.841 % | **missed** |

There is also a goal of at most 5 more handles after 10 minutes. This run was too short to tell; an earlier one on
2026-12-23 missed it with 17. In these 2 minutes they went from 699 to 684.

Most of the start is the graphics card waking up. The cost while minimised or paused comes from GPUI, which wakes up
at every refresh of the screen, seen or not. What was found out about each, on an earlier version:
[decisions/0003-ui-cost.md](decisions/0003-ui-cost.md).

## Measure it yourself

Leave mouse and keyboard alone for about 15 minutes, or 5 with `-LongSeconds 120 -ShortSeconds 30`, and keep the screen unlocked.

```
cargo build --locked --release -p tm-bench
cargo build --locked --release -p tm-app
```

Put `rs-taskmgr.exe` and `tm-bench.exe` into a folder of their own. Build the app once more with
`--features measure`, put that one beside them as `rs-taskmgr-measure.exe`, and run
`ci/measure.ps1 -Bin <that folder> -Out results`.
