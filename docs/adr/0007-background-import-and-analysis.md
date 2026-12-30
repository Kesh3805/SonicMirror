# ADR-007: Persistent background import and analysis

**Status:** Accepted · **Date:** 2026-12-30

## Context

Importing used to analyze each chosen file before returning, so a real library meant hours in
front of a disabled button, and closing the app lost the rest. Import has to take a folder,
make tracks usable at once, survive being killed, and never touch the files.

## Decision

**Listing is separate from measuring.** A scan reads only headers and tags. Each file becomes a
track without a content hash, playable immediately, and its analysis is queued in the same
transaction. Hashing, decoding and measurement happen later on worker threads.

**The queue is a catalog table with one row per track.** A row exists while work is outstanding
or has failed and is deleted in the transaction that attaches the result. Artifacts are written
and synced to disk before that transaction, so a catalog row never refers to a missing file.

- *Recovery.* At startup, running jobs return to the queue and unfinished scans run again. An
  interrupted attempt counts, and the third is final, so a file that crashes the process cannot
  do so forever.
- *Retry.* I/O and database errors are retried twice, after 5 and 10 seconds. Errors in the
  audio itself are final until the user tries again.
- *Pause and quit* return running tracks to the queue without using up an attempt. *Cancel*
  drops waiting work but keeps the tracks.
- *Changed files.* A job remembers the track revision it was claimed for. A result for an older
  revision is discarded, and a changed file loses its old measurements as soon as it is found.
- *Identical audio* reuses an existing analysis instead of being measured again.

**Scans are conservative.** They follow no links, and run one at a time. Size and modification
time decide only whether a file is read again. A track is marked missing only after a complete
scan and a check that its file is gone, so an unplugged drive changes nothing.

**Workers** number two fewer than the logical processors, between one and four. Each holds one
track, so memory does not grow with the library.

## Alternatives

- **A separate history of every job** (SAD §30) — nothing reads it yet, and one row per track
  makes duplicate work impossible by construction.
- **Hashing during the scan** — reads every byte before anything is listed.
- **An async runtime** — the work is CPU-bound; plain threads are simpler to stop and test.

## Consequences

- A track may have no content hash or measurements for a while. Views must say so.
- Two identical files measured at the same moment may both be analyzed; one result is kept.
- A moved file appears as a new track, and the old one as missing. Its analysis is reused.
  *(Changed with schema 5: once the digest shows that a new file is a missing track, that track
  takes over the path and keeps its collections. A file catalogued while the other was still
  in place counts as a copy, not a move.)*
- Two running copies of the app would share one queue without coordinating.

## Revisit when

A quick first analysis pass, per-measurement readiness, move recovery or folder watching is
added.
