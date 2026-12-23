# 0002: What the collector costs

Date: 2026-12-23. Status: measured. One goal is missed, see below.

Release build of commit `62a49cd` on the target PC (Windows 10.0.26300, 8 logical processors, about
300 processes), without administrator rights, on AC power. `tm-bench collect --interval-ms 1000` ran
for 11 minutes; `tm-bench watch` measured it from outside from minute 1 to minute 10.

| Measure | Goal | Result | |
|---|---|---|---|
| One sample | p99 ≤ 10 ms | p50 6.5 ms, p99 9.4 ms (652 samples) | met, little room |
| Mean CPU | ≤ 0.2 % of the machine | 0.61 % of one core, 0.08 % of the machine | met |
| Private working set | ≤ 10 MB | 1.6 MB at the end, 1.7 MB at most | met |
| Memory growth, minute 1 to 10 | ≤ 1 MB | 48 KB | met |
| Handle growth, minute 1 to 10 | ≤ 5 | 0 (82 handles) | met |
| Network connections | 0 | 0 | met |
| `views --rows 5000` | p99 ≤ 2 ms | see below | **missed** |

The samples run on a background thread, so 9.4 ms never delays a window.

## Views, 5,000 rows, the worst p99 of three runs

| By CPU | Tree | Filtered | By name | Groups |
|---|---|---|---|---|
| 0.7 ms | 1.9 ms | 2.5 ms | 3.8 ms | 4.1 ms |

The three slow ones turn every name or path into lower case each time. The PC has about 300
processes, not 5,000, so nobody would notice today. Proposal for the UI plan: keep the lower-case
text next to each process, where names are already read only once, and measure again.

## Compared with Windows

Against Windows' own performance counters over nearly the same second. `tm-bench` / Windows:

| | CPU % | Disk read MB/s | Disk write MB/s | Available memory GB | Commit GB |
|---|---|---|---|---|---|
| Idle 1 | 27.5 / 25.4 | 0.0 / 0.0 | 0.2 / 0.2 | 12.5 / 12.51 | 20.4 / 20.43 |
| Idle 2 | 9.6 / 10.1 | 0.0 / 0.1 | 0.0 / 0.2 | 12.5 / 12.51 | 20.4 / 20.42 |
| Idle 3 | 12.1 / 14.7 | 0.0 / 0.0 | 0.1 / 0.1 | 12.5 / 12.51 | 20.4 / 20.42 |
| Copying 2 GB, 1 | 50.6 / 53.4 | 754 / 765 | 839 / 826 | 11.8 / 11.85 | 20.4 / 20.38 |
| Copying 2 GB, 2 | 52.3 / 51.1 | 1189 / 1125 | 27 / 47 | 11.4 / 11.35 | 20.4 / 20.37 |

- The two time spans did not match exactly (0.1 s apart, 0.6 s for Idle 1), and writes come in
  bursts. That is the likely reason for the gaps in CPU and in the last write rate.
- CPU per process: 12 of 25 compared values could be read both ways, and differ by at most 0.13
  percentage points. The other 13 belong to processes that the comparison tool may not open without
  administrator rights; `tm-bench` shows them, but they are not verified.
- Network rates were not compared with Windows.
- Nobody compared the numbers with the Task Manager window by eye. Two differences are expected:
  its "Memory" column is the private working set, ours is the whole working set, which includes
  shared memory; and its CPU figure follows the clock speed, ours is busy time.
