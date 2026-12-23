# 0003: What the window costs

Date: 2026-12-23. Status: memory is within its limit; CPU, start and frames still have to be measured
on an idle PC.

The window (`rs-taskmgr.exe`, commit `2636b57`, release build) ran for 10 minutes at its default pace of
2 seconds on the owner's PC, Windows build 26300, while the owner was using it. `tm-bench watch` sampled it
every 100 ms, 5,763 times.

| | Goal | Measured | |
|---|---|---|---|
| Private working set | ≤ 50 MB | median 19.0 MB, at most 21.2 MB, 19.0 MB at the end | met |
| Handle growth over the 10 minutes | ≤ 5 | -5 (479 to 474) | met |
| Network connections | 0 | 0 (one shorter than 100 ms can be missed) | met |
| Defender scan of the program | nothing found | "found no threats" | met |
| Mean CPU at a 1 second pace | ≤ 0.3 % of the machine | - | not measured |
| CPU while covered | to record | - | not measured |
| CPU while minimised or paused | ≤ 0.02 % of the machine | - | not measured |
| Start until the list is there | p95 ≤ 300 ms | - | not measured |
| Frames while scrolling, source working or stuck | none over 50 ms | - | not measured |

- 1 MB is 1,000,000 bytes here.
- The window was minimised in 4 of 58 checks, which can lower its memory for a while.
- The mean CPU in that run was 2.8 % of one core at the 2 second pace. The PC itself was 79 % busy, so this
  says little about the program.
- The program is 14.0 MB.

`views --rows 5000`, goal p99 ≤ 2 ms, on GitHub's 2-processor machine: by CPU 0.7, by name 0.9, filtered
0.3, tree 1.5, groups 2.1 ms. To be repeated on the PC.

On the same GitHub machine, which has no graphics processor to speak of, the list was there 188 ms after the
start at the latest (3 runs), and frames took up to 63 ms while scrolling, the same with a stuck source.

## What is left

`ci/measure.ps1` on the idle PC, and the original Task Manager next to it. The numbers go into this file. A
missed goal is written down as missed.
