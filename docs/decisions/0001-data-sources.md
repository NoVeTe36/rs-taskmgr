# 0001: Where the numbers come from

Date: 2026-12-23. Status: accepted.

Measured with `spikes/api-probe` on the target PC (Windows 10.0.26300, 8 logical processors, 2 disks,
300 processes), three runs of 100 rounds, without administrator rights. The table shows the worst run.

| Question | Goal | Result |
|---|---|---|
| Reading all processes with `NtQuerySystemInformation` | p99 ≤ 10 ms | p50 3.7 ms, p99 8.5 ms |
| Is `PrivatePageCount` bytes or pages? | within 1 MB of `PrivateUsage` as bytes | bytes; 0.6 to 1.1 MB apart, see below |
| `IOCTL_DISK_PERFORMANCE` on a handle opened with access 0 | works on every internal disk | 2 of 2 disks, p99 0.005 ms for both |
| PDH `PhysicalDisk` counters | recorded only | p99 0.26 ms, but 446 ms to set up and 4.5 MB of private memory |
| Reading the network adapters with `GetIfTable2` | p99 ≤ 10 ms | p99 3.6 ms, 63 rows |
| Processes that can be opened for path and command line | recorded only | 156 of 299; the other 143 deny access |

## Decisions

- Processes: `NtQuerySystemInformation(SystemProcessInformation)`.
- Disks: `IOCTL_DISK_PERFORMANCE`. PDH is not used.
- Network: `GetIfTable2`.
- `PrivatePageCount` is read as bytes. Every value was a multiple of 4096 and close to
  `PrivateUsage`; as a page count it would mean 8 GB. Two of the three runs missed the 1 MB goal by
  0.1 MB, because the probe allocated memory between the two readings. The check that
  `WindowsSource::new` makes takes the two readings right after each other.
- Path and command line are missing for about half of the processes unless the user is an
  administrator. The app must show that plainly and stay useful without them.
