# Calls and table reports

[Reports](../../crates/rusty-air-sdr-reports/src/lib.rs) converts one ordered snapshot to CSV. The application chooses the rows, supplies their displayed values and owns the output file. Reports has no dependency on egui, the radio engine or user settings. The embedded functions and the [standalone binary](../../crates/rusty-air-sdr-reports/src/bin/rustyairsdr-reports.rs) share the same formatter.

## Running and reverting

Leave `RUSTYAIRSDR_REPORTS_PORT` unset to render in the client process. Use the optional local service on a trusted single-user machine when isolating the formatter is worth the extra copying. Build the same revision of the app and the service in the Rust workspace.

```powershell
cargo build --locked --release -p rusty-air-sdr-reports -p rusty-air-sdr-app --bin rustyairsdr-reports --bin rustyairsdr
.\target\release\rustyairsdr-reports.exe 47383
```

Run the app in a separate terminal. Port 0 on the service selects an available port. In that case set the client variable to the actual nonzero port printed by the service.

```powershell
$env:RUSTYAIRSDR_REPORTS_PORT = '47383'
.\target\release\rustyairsdr.exe
```

Stop with Ctrl+C. To restore embedded operation, unset the variable before restarting the app.

```powershell
Remove-Item Env:RUSTYAIRSDR_REPORTS_PORT -ErrorAction SilentlyContinue
```

## Data and failure behaviour

A configured export transmits the displayed report data over IPv4 loopback. This can include call identifiers, notes, tags, locations and any other contents of the selected fields. The service receives no destination path, internal table key, audio buffer or IQ stream. It writes no reports to disk. It keeps no history or payload logs. The [local transport](services.md) provides no authentication. A local process can bind a port first and read or substitute report data. Use embedded mode on shared or untrusted hosts.

Blocking calls belong on a worker. Endpoint or encoding failures are returned to the caller, with no retry. A client can request a smaller report or switch back to embedded mode for large exports. CSV quoting preserves source text, including leading formula characters. Import untrusted values as plain text when using spreadsheet applications.

## Protocol

Both directions use the [IPC framing](../../crates/rusty-air-sdr-ipc/src/lib.rs) with magic `CSV1`. Each request payload starts with one ASCII byte and then UTF-8 JSON. There is one reply per connection.

| Kind | Request values | CSV layout |
|---|---|---|
| `C` | Array of rows, each exactly 12 strings in header order | Header followed by one line per row |
| `T` | Array of triples `[title, columns, rows]` with string title, array of column strings and array of string arrays | Title, columns and rows per table with a blank line between tables |

The Calls header is `start_utc,mode,name,from,to,length_s,events,state,errors_pct,keep,note,tags`. All lines end in LF. Fields with commas, double quotes, CR or LF are wrapped in double quotes. Each embedded quote is doubled. The example request body `T[["Traffic",["Name"],[["a,b"]]]]` yields a JSON reply of `{"Ok":"Traffic\nName\n\"a,b\"\n"}`. An invalid body returns an `Err` string. Wrong magic, an oversized frame or a truncated body can close the connection before rendering.

The request limit is 4 MiB including the kind byte. The client stops serializing at that boundary. The server accepts one connection at a time and checks the encoded reply against 8 MiB. A larger response becomes an error. The client waits up to 10 s for its reply after writing. Connect, request transfer and server reply transfer each have a separate 5 s budget. These limits apply to transport and exclude rendering time on the server side. The client's reply deadline includes time in the queue and server work.

## Work and memory per export

Let N count cells, rows and tables including empty ones, B be the total UTF-8 bytes in their values, C the CSV output bytes, Q the request bytes and J the encoded reply bytes. Big M here includes newly allocated results and intermediate buffers, excluding the input already held by the caller. The formatter preserves the supplied order. It performs no sort.

| Stage | Time | Big M | Details |
|---|---|---|---|
| `cell`, `row`, `table`, `calls_csv`, `tables_csv` | O(N + B + C) | O(C) | Scan for quoting, append directly to one growing string. O(1) scratch beyond that string. |
| `encode`, `encode_tables`, `Request::write` | O(N + B + Q) | O(Q) | Stream borrowed fields into one bounded byte buffer. The client never constructs a second table tree. |
| `render` and server reply | O(Q + N + B + C + J) | O(Q + N + B + C + J) | The server parses owned strings and vectors. Their headers can dominate when many cells are empty. IPC serializes the reply before checking its size. |
| `export_calls`, `export_tables` over loopback | O(N + B + Q + J + C) | O(Q + J + C) | Client serializes once, writes, reads and decodes one JSON string. Network wait is separate from CPU work. |
| `serve` | Sum of served request costs | Maximum of one request's server cost | Sequential processing, excluding OS socket queues. A slow peer can delay the next request. |

Both modes remain linear. The wire limits bound transmitted bytes and do not bound the entire process working set to those sizes. The process option trades additional peak memory, scheduling and serialization for process isolation. There is no expected latency benefit for small CSV files.

## Verification

```text
cargo test --locked -p rusty-air-sdr-reports
```

[Unit tests](../../crates/rusty-air-sdr-reports/src/tests.rs) cover exact output, Unicode, empty data, malformed bodies, omitted keys and request limits. The [loopback test](../../crates/rusty-air-sdr-reports/tests/loopback.rs) launches the real service on an ephemeral port, then checks both public export calls in a child process against the embedded implementation.
