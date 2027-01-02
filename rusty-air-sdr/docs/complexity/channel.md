# Tuning and channel width

The app converts pointer positions to Hz and applies receiver commands. Core
decides where to tune. Modes translates between receiver settings and filter
edges. Both calculations run in the caller, so pointer movement requires no
IPC, blocking wait or sample transfer.

The bounds below are per call. M counts peak additional memory, including
returned data and excluding borrowed inputs. R is the number of registered
modes, P the number of settings and V the bytes in the fields searched or
parsed. C counts choices plus their text bytes, L the selected label length
and B all owned bytes in a settings list, including nested choices. Mode IDs
and numeric types have bounded size. The registry is already initialized.

| Source and operation | Time O | Peak M | Reason |
| --- | --- | --- | --- |
| [core/tuning.rs](../../crates/rusty-air-sdr-core/src/tuning.rs) · `tune_plan`, `snap_offset`, `kept_offset`, `room_for` | O(1) | O(1) | Compare the offset with 45% of sample rate, round to a grid, or clamp two bounds. |
| `held_offset` | O(1) | O(1) | Check at most three adjacent grid points. |
| `drag_step` | O(1 + D) | O(1) | D decimal divisions until the step fits the limit or drops below 10 Hz. D grows logarithmically with the step for a fixed limit and is bounded for finite f64. |
| [modes/channel_width.rs](../../crates/rusty-air-sdr-modes/src/channel_width.rs) · `mode_band`, `tuning_step` | O(R) | O(1) | [Registry lookup](../../crates/rusty-air-sdr-modes/src/registry.rs) scans mode IDs. The following arithmetic has fixed cost. |
| `text`, `number`, `shortwave_width`, `listens_at`, `of_mode` | O(P + V) | O(1) | A bounded number of scans and numeric conversions, borrowing strings. |
| `channel_band` | O(R + P + V) | O(1) | Registry defaults, mode-specific rules, then generic width or cuts. |
| `is_live` | O(1) | O(1) | Fixed table of literal modes and keys. |
| `shown` | O(P + B) | O(P + B) | Shortwave may copy all settings to replace the automatic width. Other modes borrow in O(1) time and memory. |
| `in_use` | O(P + B) | O(P + B) | Filter and clone live settings. The shortwave copy and resulting list can coexist. |
| [modes/channel_edges.rs](../../crates/rusty-air-sdr-modes/src/channel_edges.rs) · `Side::sign`, `tidy` | O(1) | O(1) | Fixed arithmetic. |
| `width_value` | O(L) | O(1) | Parse a numeric prefix from a single label. |
| `rule`, `setting` | O(P + V) | O(1) | Resolve the detector or demodulator and find the corresponding parameter. |
| `resolve`, `reach` | O(P + V + C) | O(1) | Round a numeric setting or scan choices once per edge. Reach resolves two edges with borrowed labels. |
| `value_at` | O(P + V + C) | O(1 + L) | Only a command needs an owned key and selected label. |

## Trade-offs

* **High priority for correctness.** One implementation of mirrored sideband
  cuts, CW and off-centre shortwave keeps the marker and receiver in agreement.
  The edge tests feed commands back into real receivers and check both edges.
* **Small performance win with low risk.** Previously `reach` built and
  discarded two strings per adjustable edge. It now uses numbers and borrowed
  labels. Choice ranking parses each candidate once and retains the first
  equal match. Overall scans remain linear. This is a count of operations,
  not a measured frame-rate improvement.
* **Defer indexing.** An index would add storage and invalidation work to
  dynamic settings. Profile `channel_band` registry scans and shortwave
  copies before adding a cache.
