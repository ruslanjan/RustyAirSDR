# Panel dispatch and receiver controls

The [register](../../tools/panel_bounds.py) covers 127 production bodies. The four required panel methods without bodies are declarations. A default trait method describes only that default. Calls on actual panel objects can run a completely different implementation.

## Reading the bounds

Time counts work per invocation. Peak M includes new outputs, retained allocations and temporary copies. Exclude pre-existing inputs. Assume geometric growth and constant allocator overhead for raw buffers. Count old and new sizes when replacing data. Each dimension has a minimum of one. Fixed-width formatting and comparisons are bounded. The mode registry is warm. All runs are conditional on successful allocation. The bounds describe computation and allocations, with elapsed waits tracked separately.

| Terms | Meaning |
|---|---|
| P, R, G | Panels, receiver slots including free ones, mode catalog entries. R is capped at four in this build. P also bounds the number of panels on a workspace page. |
| O, L, E | Open or requested panel IDs, dock tree nodes, input events in a frame |
| Q, A, C | Maximum entries in an involved vector of pending commands or memories, gain stages including stored settings, commands dispatched |
| W | Maximum bytes in one relevant string, including paths, labels, arguments, server names, settings values and formatted output |
| B, K | Total relevant input and output records and bytes, including serialized or malformed data, and number of settings keys or key occurrences |
| D, S | Device records including RTL, saved servers or server vector capacity |
| F, V | Directory entries examined and temporary files attempted during recovery |
| I, J | Aggregate time and peak additional memory of delegated work. Include framework drawing, panel methods and callbacks, receiver construction, engine and driver calls, OS services, file and directory operations, queue internals, destruction of opaque payloads and platform lifecycle hooks. Sum all applicable calls for I, and count simultaneously live results, stacks and scratch for J. |

## Dispatch per frame

[Panel defaults and requests](../../crates/rusty-air-sdr-app/src/panels/mod.rs) borrow the current snapshot and new decodes. The request object collects commands, opens and memories. Commands and memories each have a fixed 64-entry admission limit in the panel API. An open request instead tests membership by scanning the current IDs, which can incur quadratic total comparisons across a batch of distinct IDs. Moving a tap or command into an accepting queue avoids a deep copy. Include destruction in I and J for rejected commands.

The [dispatcher](../../crates/rusty-air-sdr-app/src/app/platform.rs) must call tick on closed panels too. A registry lookup may scan G entries. Let Z be the size of the parameter list including choices and pending replacements, N the number of parameters and H the number of pending edits.

* ContextT = 1 + G + N + W (1 + H). ContextM = 1. Follow calls for USB or LSB uses the [borrowed detector](gesture-bounds.md) to check the active parameter and pending edits once per pass. Each panel receives a fresh constant-size context with a shared request queue. See [search planning](receiver-bounds.md) for the worker controls.
* PanelT = ContextT + P W (P + L + log(2+O)) + B + RequestT. PanelM = ContextM + P + W + L + B + RequestM. Account for membership in the page list, dock traversal and the open set, plus destruction of old frame messages in B. Panel IDs are borrowed. Deferring removals until the loop ends stores up to P references in the close list. The panels themselves are moved out and back as a vector header. Each callback may do independent work, included in I and J.
* SlotT = ContextT + P + RequestT. SlotM = ContextM + RequestM. A slot visits each panel even if one has drawn controls already. The page variant asks just one panel for a section after locating it and may fall back to drawing its whole contents.

## Source and radio widgets

[Source selection](../../crates/rusty-air-sdr-app/src/widgets/source.rs) launches a background device scan. The refresh bound allows release of an old device list if thread creation fails. On success add enumeration and construction work from the [radio drivers](radio-bounds.md) on the worker and O(D W) retained lists. At most one pending scan per picker is tracked. Polling an empty result takes constant time. Replacing the old result can destroy D records. The Driver selector can check a vendor library even while its list is closed. Include first-load work and any lock waits when profiling.

* MatchT = D W². MatchM = D + W. The [device match](../../crates/rusty-air-sdr-sdr/src/listed.rs) parses the user's argument string and each relevant candidate. It scans the requested options in reverse for each listed option. Each string holds at most O(W) pairs, each lookup and serial suffix comparison can cost O(W), and the candidates with matching values occupy a vector of references. Checking numbered entries can require parsing them again.
* SourceT = MatchT + S W + I. SourceM = MatchM + S W + J. The picker clones the current driver strings for comparison and can perform a second match for the open menu. The [server iterator](../../crates/rusty-air-sdr-app/src/settings_servers.rs) constructs two lazy filters in constant time. Consuming them traverses the list twice and the UI clones selected entries. Favourites can exceed the recent server limit. Include the mode picker in I and J when choosing a test signal. The separate secret masking helper can rescan the remaining suffix for absent argument names after every match.
* PresetT = B log(2+B) + W + I. PresetM = B + W + J. [Radio settings](../../crates/rusty-air-sdr-app/src/widgets/radio_settings.rs) can parse all presets to show a menu or replace a name. Include all preset bytes and count vector growth in B. [Preset parsing and application](store-bounds.md) use ordered keys. The converter, sampling and decimation menus have fixed option counts.

## Receivers and persistence

The [receiver host](../../crates/rusty-air-sdr-app/src/receivers.rs) runs each background receiver, paints the selected one and consults each receiver for sharing and transmit status. [Receiver chips](../../crates/rusty-air-sdr-app/src/receivers/row.rs) can reconstruct the summary for both the dot and the chip. Each summary can query panels and the mode registry. The host can search for the first unused slot by scanning existing receivers for each candidate.

* SaveT = R P + B log(2+K) + I. SaveM = R + B + J. Include all serialized settings, panel texts, key bytes and existing and replacement file data in B. Ordered key updates compare variable length prefixes. Charge panel-specific conversion, retry queues, and the inner receiver save to I and J as described in [application flow](flow-bounds.md).
* ParseT = B + K W log(2+K). For the [settings map](../../crates/rusty-air-sdr-app/src/settings_file.rs) assume linear token processing for flat RON string pairs plus ordered insertion, including duplicate and failed keys. Include parser overhead outside this model separately. Formatting iterates ordered entries once and includes escaping and output growth.
* RestoreT = F W log(2+F) + V ParseT + I. RestoreM = F W + B + J. For recovery use B and K for the largest individual candidate or settings file and include each fixed additional file in V. Sorting newest candidates can compare whole paths. Candidate reads are sequential. Include retries, backup comparison, renaming and rebuilding window state. Startup can also wait for previous writes.

For a visible lag investigation, measure settings saves with a real test store. The screenshot and no-store harnesses skip that path. After a click a save can run about 500 ms later. A held drag normally spaces later saves by at least three seconds. Focus loss can trigger an immediate save. [File writes](store-bounds.md) are queued, while serialization of app and panel settings and construction of the outer RON text still run on the calling thread. Separate these costs from the visible frame that first triggered the save.
