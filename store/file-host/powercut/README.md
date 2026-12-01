# Byte-store power cuts on Linux

Run `python3 -B store/file-host/powercut/run.py` from the worktree for the short
reading on both file systems and both methods. The command exits 1 for a
recovery finding and 77 when its dedicated guest is unavailable. It leaves the
guest stopped and writes the table, PIDs and recordings under `target/powercut/`.

Add `--store sqlite` to run the same schedules through `SqliteDirectory`.
The SQLite arm has no second reader. It reads every row of the reopened store
through the store port and compares the rows and epoch with the external ledger. The rows must equal a
whole submitted prefix that includes all acknowledged strict commits in the
current lifetime. The table prints raw flags by kind for every store.

| Reading | Additional arguments |
| --- | --- |
| Long block replay, 2,000 commits per file system | `--method a --commits 2000` |
| 200 VZ cuts per file system, each from the start of a seeded schedule | `--method b --commits 400 --cuts 200` |
| VZ cache probe | `--method probe` |
| F2FS with barriers enabled | `--method a --fs f2fs-barrier` |
| Native format 2, short reading on both file systems and both methods | `--native` |
| Native format 2, long block replay on one file system | `--native --method a --fs ext4 --commits 2000`, or `--fs f2fs` |
| Native format 2, long block replay on F2FS with flushes kept | `--native --method a --fs f2fs-barrier --commits 2000` |
| SQLite, long block replay on F2FS, without and with flushes | `--store sqlite --method a --fs f2fs --commits 2000`, or `--fs f2fs-barrier` |
| Relaxed writes judged as strict | `--store sqlite --method a --fs ext4 --relaxed-control` |
| The four negative controls, with ext4 as the block-replay control | `--method seeds --commits 80` |

## Guest

Use Lima 2.2 on Apple Silicon and the repository's pinned Rust toolchain with
`rustup target add aarch64-unknown-linux-musl`. The rig cross-builds a static
ARM64 guest binary with the toolchain's linker. Only the binary and the guest
scripts are sent over SSH.

For SQLite, the rig compiles the bundled C with
`/opt/homebrew/bin/zig cc -target aarch64-linux-musl` and archives it with
`/opt/homebrew/bin/zig ar`. It sets these tools for the ARM64 Linux Cargo target
and disables the C build helper's default target flags.

```sh
limactl disk create exact3-data-powercut-data --size 256MiB --format raw
limactl start --yes --name exact3-data-powercut --vm-type vz --cpus 4 --memory 8 \
  --disk 30 --mount-none --containerd none \
  --set '.additionalDisks = [{"name":"exact3-data-powercut-data","format":false}]' \
  template:ubuntu-24.04
limactl shell --workdir /tmp exact3-data-powercut sudo apt-get update
limactl shell --workdir /tmp exact3-data-powercut sudo sh -c \
  'apt-get install -y --no-install-recommends e2fsprogs f2fs-tools dmsetup strace "linux-modules-extra-$(uname -r)"'
limactl stop exact3-data-powercut
```

The raw disk is formatted for every VZ trial. The guest requires it to be the
only 256 MiB disk and to have no partitions or mounts. The Mac retains each
submission and reply in its own synced ledger before it confirms the record
over SSH. A submitted value is losslessly represented by its key, length and
repeated eight-byte word. Each lifecycle operation also records its start and
return. Destroy resets the on-disk epoch to zero, after which the next writer
uses a higher epoch.

| File system | Linux mount options |
| --- | --- |
| ext4 | `discard,noatime,nosuid,nodev,noauto_da_alloc,data=ordered,user_xattr,barrier=1` ([Android HiKey userdata](https://android.googlesource.com/device/linaro/hikey/+/refs/heads/main/hikey960/fstab.hikey960)) |
| F2FS | `noatime,nosuid,nodev,discard,reserve_root=32768,resgid=1065,fsync_mode=nobarrier` ([Android Crosshatch userdata](https://android.googlesource.com/device/google/crosshatch/+/ee7bf21303cb8512815874c1f49383d311f61d55/fstab.hardware)) |

Both option strings match the cited files; they are not checked against a
running phone. Android-specific encryption, quota and boot services are outside
these Linux mounts. Each recording keeps the kernel's mounted options, which add
its defaults; F2FS lowers `reserve_root` to 6528 on the 256 MiB volume. The F2FS barrier control changes `fsync_mode` to `posix`. With `nobarrier` an
fsync sends no flush, so a block replay can lose acknowledged writes.
Method A on `f2fs` puts raw flags in Unflushed except for reader disagreement,
continuation and host epoch, which stay in Findings. All other arms put every
flag in Findings. Method B keeps every write the guest completed, which is the
cache that `nobarrier` assumes. The writer uses
a 64 KiB store freeze threshold and 16 KiB maintenance slices to exercise
publication and retirement frequently, on the normal file host.

## Cuts and recordings

Method A materializes every recorded flush or FUA boundary, each strict or
lifecycle receipt, and the first open submission. It samples other logged
writes and ledger marks at 1/32 using the writer seed XOR `0xA572C0`, and
XOR `1` again for the independent mark sampler. A mark follows confirmation
on the Mac and precedes the writer's next step. At an intervening boundary the checker uses
the last marked external record. Each cut mounts a clean copy-on-write view
of the replay prefix. When the recovery mount and open log writes before
inspection completes, a seeded sample of that recovery log is replayed onto
another fresh view. A final clean replay checks the recorded end state. The
log represents block writes reported by the Linux target and one order in
which writes between barriers can reach disk. Discarded sectors read back as
zeros in the replay. [Kernel log-writes documentation](https://docs.kernel.org/admin-guide/device-mapper/log-writes.html)

Method B selects a submission or lifecycle operation and a delay in 0–5,999
microseconds from the writer seed XOR `0xB572C0`, then sends SIGKILL to the
recorded VZ PID. The Mac and its caches stay live. Lima 2.2.1 uses cached disk
images and `Fsync` synchronization for the raw data disk. Guest flushes request
host fsync, which does not ensure a physical drive has emptied its own
cache. The probe compares the host disk image with guest reads after reboot.
[Lima VZ disk attachment](https://github.com/lima-vm/lima/blob/v2.2.1/pkg/driver/vz/vm_darwin.go#L595-L609)

A Method A archive holds a formatted base and the earliest retained prefix
for each finding kind, including a separate prefix for recovery findings.
A Method B archive keeps the smallest observed ledger and pre-recovery disk
image for each finding kind. Both include up to ten nearby file operations.
Writer timestamps for a block-log cut are bracketed by the surrounding ledger
marks.

SQLite recordings include the time to obtain the first recovery handle or
refusal, with any retry at the recorded epoch included, and the file names
present before opening. Method A saves those observations in `cuts.jsonl` in
each archive. Method B saves them in its trial summaries.

To repeat a saved recovery, start the dedicated VM after the reading and
unpack the selected archive into `/var/tmp/exact3-data-powercut` in the guest.
Use the binary and scripts from that reading's `guest.tar`.
Run the following through `limactl shell --workdir /tmp exact3-data-powercut`.
Pass the case argument for a Method A finding or file-loss seed and omit it
for a Method B archive.

```sh
sudo python3 /var/tmp/exact3-data-powercut/guest_run.py reproduce FILESYSTEM ARCHIVE_DIRECTORY [CASE_DIRECTORY]
```

The strict-sync seed replaces the first strict commit's one traced file
fsync with a successful return. The directory and retirement seeds change
a replay view by losing a new synced file's name and by unlinking a frozen
log that a later manifest retires. They compare with unchanged replay views
at the same cuts. The half-batch seed substitutes a subset comparison for
the equality required by the ledger.

Use `--native --fs ext4` for the short format 2 run on ext4 alone. A native
Method A reading also counts its recovery cuts by what the recovery open did to the logs.
It compares the incarnation's `l<n>` files before and after inspection.
`recovery-fresh-log` means the open made a new log file.
`recovery-same-log` means it wrote into a log it found, such as the closing floor
after a stopped writer's synced copied group. `recovery-logs-unchanged` means it
wrote no log.

The native arm takes the host's verdict after it has opened the store and read
every row, because the host checks a run file's length at its first use, not at
open (LLP 1172.026.004.002.001 §1, item 5). An image both readers refuse, the host
at open or at its full read, is `damage`. `reader-disagreement` means one side
returned rows the other refused, or both returned rows that differ. Every
inspection that reads a whole ledger prefix prints `LOST n`, the acknowledged strict
commits that prefix lacks, and Method A writes each cut's lines to `cuts.jsonl` for
every store.

On F2FS, with or without flushes, a recovery cut can leave a file the root names
shorter than its published end. F2FS keeps a regular file's `fdatasync` only in its
roll-forward chain until the next checkpoint. The recovery mount's first write
replaces those chain node blocks in place, without the fsync mark, before its own
checkpoint. A recovery cut between the two loses the tails of files the writer
synced and the root named. The independent reader refuses at once; the host opens
and refuses the first read of the short file. Both refuse, so the image is `damage`.
With flushes kept, F2FS can also lose one `fdatasync` at a single cut: the block log
holds the data write and the flush but no node write, and the file reads its old
contents. Both stores show this after a new file's first strict commits, so a
`lost-strict` on `f2fs-barrier` needs that check before it is taken as the store's.

Before the controller observes
the first successful creation, a missing selector must refuse open. The checker
reports this cut as an absent partition. Once creation is acknowledged, loss of
the selector is a recovery finding.
