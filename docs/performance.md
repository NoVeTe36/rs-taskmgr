# Performance

Measured on one laptop: Windows 11, Core i5 of the 11th generation with 8 logical processors, 144 Hz screen, plugged
in, with about 280 processes. Release builds. Another computer gives other numbers, so compare only what was
measured on the same one. Processor time is in percent of the whole machine. 1 MB is 1,000,000 bytes.

A goal that was missed is marked as missed.

| | Goal | Measured | |
| --- | --- | --- | --- |
| Private memory over 10 minutes | 50 MB | median 21.9 MB, at most 24.2 MB | met |
| Processor time, reading every second | 0.3 % | 0.156 % | met |
| Processor time while minimised | 0.02 % | 0.195 % | **missed** |
| More handles after 10 minutes | 5 | 17 | **missed** |
| Start until the list is there | 300 ms | median 492 ms, at most 1,820 ms | **missed** |
| Longest frame while scrolling | 50 ms | 8.5 ms | met |
| Sorting and grouping 5,000 processes | 2 ms | 1.5 ms | met |
| Network connections | 0 | 0 | met |

These numbers are from 2026-12-23, before the window got its present layout,
and have not been measured again since. The processor times were read from
the clock ticks of Windows, which are coarse for a window that rests, so take them as rough.

Most of the start is the graphics card waking up. The cost while minimised comes from GPUI, which wakes up at
every refresh of the screen, seen or not. The number of handles stopped growing after the 10 minutes. What was found
out about each: [decisions/0003-ui-cost.md](decisions/0003-ui-cost.md).

## Measure it yourself

Leave mouse and keyboard alone for about 15 minutes and keep the screen unlocked.

```
cargo build --locked --release -p tm-bench
cargo build --locked --release -p tm-app
```

Put `rs-taskmgr.exe` and `tm-bench.exe` into a folder of their own. Build the app once more with
`--features measure`, put that one beside them as `rs-taskmgr-measure.exe`, and run
`ci/measure.ps1 -Bin <that folder> -Out results`.
