# Architecture Decision Records

Each ADR records the context, the decision, the alternatives considered, the consequences, and
the conditions under which the decision should be revisited. ADRs are immutable once accepted;
a change of direction is a new ADR that supersedes the old one.

| ADR | Title | Status |
|---|---|---|
| [001](0001-local-first-desktop.md) | Local-first native desktop architecture | Accepted |
| [002](0002-tauri-and-rust-core.md) | Tauri and a Rust computational core | Accepted |
| [003](0003-modular-monolith.md) | Modular application instead of services | Accepted |
| [004](0004-sqlite-and-artifact-cache.md) | SQLite catalog and external artifact cache | Accepted |
| [005](0005-streaming-decoding.md) | Streaming audio decoding and processing | Accepted |
| [006](0006-content-addressed-cache.md) | Content-addressed analysis caching | Accepted |
| [007](0007-background-import-and-analysis.md) | Persistent background import and analysis | Accepted |
| [009](0009-versioned-feature-schema.md) | Versioned acoustic feature schema | Accepted |
| [010](0010-exact-similarity-pca-baseline.md) | Exact similarity and PCA baseline | Accepted |
| [013](0013-read-only-media.md) | Read-only original media policy | Accepted |
| [016](0016-native-playback.md) | Native playback on cpal in its own crate | Accepted |
| [017](0017-quick-first-pass.md) | Quick first pass and per-lens readiness | Accepted |
| [018](0018-paired-playback.md) | Paired playback and loudness matching | Accepted |
| [019](0019-alignment.md) | Alignment evidence and gated subtraction | Accepted |
| [020](0020-band-monitor.md) | Band monitor and playback under load | Accepted |
| [021](0021-hearing-and-separation.md) | Hearing models and derived separation | Accepted |
| [022](0022-temporal-lanes.md) | Streams over time and what is read from them | Accepted |

ADRs 008, 011, 012, 014 and 015 from the PRD are pending.
