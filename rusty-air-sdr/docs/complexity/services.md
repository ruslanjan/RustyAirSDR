# Local services and application boundaries

The existing [headless radio server](../../crates/rusty-air-sdr-remote/src/bin/rusty-air-sdr-server.rs) owns a receiver and can serve its own web UI. The desktop program still owns its own engine. Launching two programs against one device can contend for the hardware. The new analysis and release services need no SDR hardware.

```mermaid
flowchart LR
    UI[Desktop or phone UI] --> T[Core tuning and modes passband policy]
    UI --> E[Local engine]
    E --> D[Source, DSP, receivers, audio]
    UI --> S[Search worker]
    S --> A[Embedded detector]
    S -. PSD1 .-> P[Analysis process]
    P --> A
    UI --> W[Update worker]
    W --> U[Embedded release lookup]
    W -. UPD1 .-> R[Update process]
    R --> U
    U --> G[Fixed GitHub releases endpoint]
    H[Headless radio server] --> E2[Its own engine instance]
```

Solid arrows to a library mean the caller executes the code in its own process. For each worker choose either its direct call or the dotted loopback route. The optional processes reuse the same library implementation. The app does no automatic discovery or service startup. Channel tuning, sample clocks, live FFTs, decoding, audio and transmit safety stay local. No request contains raw I/Q, a filename, station coordinates or a user-selected URL.

## Run on a trusted single-user workstation

Build from the `rusty-air-sdr` directory. These optional executables are source-build targets outside the existing release installers. Use the same revision for client and server. A normal app installation needs no changes.

```powershell
cargo build --release --locked -p rusty-air-sdr-analysis -p rusty-air-sdr-updates -p rusty-air-sdr-app --bin rustyairsdr-analysis --bin rustyairsdr-updates --bin rustyairsdr
```

Run each desired service in its own terminal. Replace `target` with your Cargo target directory if configured. Each prints its bound address. Port 0 lets the OS choose a free port.

```powershell
.\target\release\rustyairsdr-analysis.exe 47381
.\target\release\rustyairsdr-updates.exe 47382
```

In the app's terminal, set just the variables you need. Start a radio or recording, open Signal identifier and select Find transponders. Use Check for updates to request release metadata. The F-Droid build keeps its existing update policy.

```powershell
$env:RUSTYAIRSDR_ANALYSIS_PORT = '47381'
$env:RUSTYAIRSDR_UPDATES_PORT = '47382'
.\target\release\rustyairsdr.exe
```

Stop a process with Ctrl+C. A configured endpoint failure is reported on the next request, with no silent retry to an external network. To revert, unset the corresponding variables in the launching shell and restart the app. No settings file or database migration is involved.

```powershell
Remove-Item Env:RUSTYAIRSDR_ANALYSIS_PORT, Env:RUSTYAIRSDR_UPDATES_PORT -ErrorAction SilentlyContinue
```

## Wire contract and limits

[Transport](../../crates/rusty-air-sdr-ipc/src/lib.rs) uses one request and one reply per TCP connection on IPv4 loopback. Both frames begin with four ASCII bytes naming the service and version, then an unsigned little-endian 32-bit payload size. Check both fields before allocating the body. A malformed header closes the connection. Valid requests receive UTF-8 JSON containing one `Ok` value or `Err` string. Unknown versions fail closed. Keep these ports private. Any local process can make requests, trigger a GitHub lookup or occupy a service, and a process that binds a configured port can impersonate the service. No authentication, TLS or LAN support is provided for IPC.

* [PSD1](../../crates/rusty-air-sdr-analysis/src/lib.rs) accepts f64 sample rate and minimum symbol rate, then 256–262,144 f32 power bins, all little-endian. Limits are 1–10¹² samples/s, 10,000–50,000,000 Bd, finite bin magnitude ≤2,000 dB. As in the detector, non-finite bins contribute the noise floor. Reply is an array of [transponder records](../../crates/rusty-air-sdr-analysis/src/transponders.rs) with relative frequencies, up to 4 MiB encoded. Request size is 16 + 4N bytes. The client retains the original RF centre. Maximum app FFT size is 65,536. No request is sent on each frame.
* [UPD1](../../crates/rusty-air-sdr-updates/src/service.rs) accepts zero bytes. A successful reply is either null or a pair like `{"Ok":["v0.2.60",false]}`, up to 4,096 bytes. The client validates the tag, builds a URL under the project's GitHub releases page and evaluates its own build version. Only the lookup side contacts GitHub, with a 20 s global timeout and 4 MiB body limit. The application initiates this through the existing button. While deployed separately, any local client can trigger that request.
* The server handles one connection at a time. A slow peer delays subsequent work. Connect, request transfer and server reply transfer each have 5 s budgets. The client waits up to 15 s for PSD1 or 25 s for UPD1 including queueing after its write. Budgets exclude scheduling, name resolution where applicable and local processing. Receive and send deadlines span partial operations. No retry storm, background polling or per-connection thread pool. Reply limits govern wire size, with serialization occurring before the final size check.
* The UI starts one search per panel, polls without blocking and requests repaint on completion. Each result page draws at most 12 rows. The update worker synchronizes its short state transitions separately from network I/O. Server and UI failures are isolated at the request boundary. A process exit drops in-flight work. Restart manually and retry.

## Costs per request

| Stage | Time O | Peak M | Model |
|---|---|---|---|
| Dispatch search | N | N | The frame thread copies N bins into an owned buffer and starts one worker. The copy is 256 KiB at 65,536 bins. Polling pending work is O(1). |
| Floor and run finding | N + S² | N + S | Prefix sums, segmented percentile selection and smoothing over N bins. Reject up to S outlying segments, scanning all S each time. S is about 32 in the implementation. The four full f64 arrays alone use roughly 32N bytes. |
| Valleys, roll-off and ordering | N + P W + R log R | N + R | P disjoint parts, W smoothing width. Each edge search can extend O(W) outside the part, so conservatively allow overlapping searches. Sort R survivors. Memory includes runs, parts, medians and returned rows. |
| Table | min(12,R) per frame | R + min(12,R) | Display strings and widgets are built for one page. The complete numeric result stays available. |
| Release selection | B + A L | B + L | B response bytes, A releases of maximum tag length L. Materialize the JSON and compare numeric parts. For bounded object keys and fixed schema. Version verdict alone costs O(L) time and storage. |
| IPC | B + Y | B + Y | B input bytes, Y encoded result bytes, fixed-size record fields. Add buffers on each side, serialization scratch, detector state, thread stacks and separate process overhead. |

## Checks

```powershell
cargo test --locked -p rusty-air-sdr-analysis -p rusty-air-sdr-ipc -p rusty-air-sdr-updates
cargo test --locked --release -p rusty-air-sdr-analysis --test process -- --nocapture
```

The process test starts an ephemeral loopback listener, sends a wrong-service frame and compares the actual client with the embedded detector for one synthetic carrier and a non-finite bin. The update test uses a local wire fixture and covers valid, absent, malformed and failed releases without making a GitHub call. Live GitHub and real SDR tests are separate.

| Bins | Direct detector | Loopback round trip |
|---:|---:|---:|
| 4,096 | 0.253 ms | 2.642 ms |
| 8,192 | 0.318 ms | 0.908 ms |
| 65,536 | 2.082 ms | 3.497 ms |

One optimized Windows run per size, same order as the test, with other builds active. The process was already running. Connection setup is included. These are smoke timings and do not estimate typical latency, tails, frame rate or sustained CPU usage. The extra cost supports using embedded execution by default.
