# 0003: What the window costs

Date: 2026-12-23. Status: memory and frames are within their limits. CPU is not decided. **Missed: the start,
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
  the CPU goals that were met. Counting
  cycles later showed that the ticks cannot be trusted: see below.
- **Handles.** They fell to 710 after the 10 minutes and stayed there for the 4 minutes that followed, so this
  does not look like a leak. It is not proof either.

## What was found afterwards

Measured on GitHub's Windows machines, which have 2 logical processors and draw without a graphics card. The
numbers of one machine cannot be compared with those of the owner's PC, only with each other.

- **`GetProcessTimes` cannot measure an idle window.** For a paused window it said 0.000 %, 0.950 % and
  0.633 % of one core in three runs, while the cycles said 0.618 %, 0.450 % and 0.835 %. So the CPU
  goals above, met or missed, are not decided. `tm-bench watch` now counts cycles too, for each thread.
- **CPU while minimised comes from GPUI.** Our threads (`collector`, `icons`) used nothing. All of it was GPUI's
  `VSyncProvider` thread, which invalidates every window at each refresh of the screen, seen or not, and the main
  thread, which answers. It does the same for a paused window. The cost should grow with the refresh rate,
  which is 144 Hz on the owner's PC.
- **A change in GPUI helps.** With a trial copy of `gpui_platform_windows` (branch `try-idle-vsync`) whose thread
  wakes up 10 times a second while no window can be seen, a minimised window used 0.176 % of one core instead of
  0.748 %. These were two machines; paused, where the trial changes nothing, the second one was about a quarter
  cheaper too. GPUI 0.3.0 has no setting for this. Not adopted: it means keeping a changed copy of that crate.
- **The start.** Our own work is not what it waits for: the processes were read after about 35 to 60 ms, before
  there was a window. The window came after 90 to 120 ms and the list after 145 to 180 ms. The rest is the start
  of the program, GPUI, the graphics driver and the window. Giving the list to the very first draw did not make
  it come sooner in any way that the runs could show, so that change was dropped.
- **The start on the owner's PC is mostly the graphics card.** Measured there on 2026-12-24, commit `7ffa291`:
  the program reaches `main` after 93 to 100 ms, the platform after about 118, the graphics device after about
  400 and the window after about 435. GPUI starts the first adapter that Windows lists, the GTX 1650. Its device
  takes 287 to 329 ms the first time in a process; that of the Iris Xe takes 49 to 51. The very first start of
  the new program took 1,585 ms until `main`, perhaps because Defender scanned it, which was not looked into.
- **Nothing else from that run counts.** Windows was locked, so nothing was drawn. In those 10 minutes at a
  2 second pace, memory had a median of 20.4 MB and the handles ended where they began (680).

## What is left

Try the start with the Iris Xe, and measure the CPU in cycles with the screen unlocked, both on the owner's PC.
Compare with the original Task Manager.
