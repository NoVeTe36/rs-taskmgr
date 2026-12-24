# 0003: What the window costs

Date: 2026-12-23. Status: memory, frames and CPU while in use are within their limits. **Missed: the start,
CPU while minimised as measured, and the handle count.**

`ci/measure.ps1` ran once, 15 minutes, on the owner's PC while nobody used it: commit `7c4190d` (with actions,
icons and charts), release build, Windows build 26300, 8 logical processors, 284 processes, plugged in, High
performance, two screens at 144 Hz, GTX 1650 and Iris Xe. The whole machine was 8 % busy before and after.
CPU is in percent of the machine: the time of one processor, divided by 8.

| | Goal | Measured | |
|---|---|---|---|
| Private working set, 10 minutes | ≤ 50 MB | median 21.9 MB, at most 24.2 MB, 22.3 MB at the end | met |
| Mean CPU at a 1 second pace | ≤ 0.3 % | 0.156 % | met |
| Mean CPU at the default pace of 2 seconds | to record | 0.256 % | |
| CPU while paused | ≤ 0.02 % | 0.0065 % | met |
| CPU while minimised | ≤ 0.02 % | 0.195 % | **missed** |
| CPU while covered, 1 second pace | to record | 0.654 % | |
| Handle growth over the 10 minutes | ≤ 5 | 17 (703 to 720) | **missed** |
| Start until the list is there, 10 runs | p95 ≤ 300 ms | median 492 ms, at most 1,820 ms | **missed** |
| Frames while scrolling | none over 50 ms | at most 8.5 ms; 7.8 ms with a stuck source | met |
| Sorting and grouping 5,000 rows | p99 ≤ 2 ms | at most 1.5 ms (tree) | met |
| Network connections | 0 | 0 (one shorter than 100 ms can be missed) | met |
| Defender scan of the programs | nothing found | "found no threats" | met |

1 MB is 1,000,000 bytes here. The program is 16.5 MB. An earlier run of the version without actions, icons and
charts (`2636b57`) had a median of 19.0 MB.

## What the missed ones may mean

- **Start.** Not explained yet. The numbers do not say which part takes the time, nor which run was the slowest.
- **CPU while minimised.** The numbers contradict each other: a second of pace costs less than two, and a
  covered window more than a visible one. `tm-bench` reads `GetProcessTimes`, which Windows may count in whole
  clock ticks of 15.6 ms. Work that starts with the tick is then counted too high, and other work too low.
  While nothing of a window can be seen, GPUI may wait with a timer instead of the screen, which would fit.
  This is a guess from reading GPUI's source. Counting processor cycles would tell. The same doubt holds for
  the CPU goals that were met.
- **Handles.** They fell to 710 after the 10 minutes and stayed there for the 4 minutes that followed, so this
  does not look like a leak. It is not proof either.

## What is left

Measure CPU in cycles, time the parts of the start, and compare with the original Task Manager.
