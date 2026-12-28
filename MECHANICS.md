# MECHANICS — what the original program does, and where it says so

Everything below was read out of `IDMan.exe` (7,244,656 bytes, PE x86, SHA-256
`b5d1156c…0601b2`, target `t_b5d1156cf5c2`) with the Craft Anything tools
(`core_target_open`, `core_target_triage`, `native_strings_find`,
`native_bytes_show`, `native_xrefs_list`, `native_function_pseudocode`).
Addresses are virtual addresses in the analysed image. No decompiled code was
copied into this program: only the values, formats and rules listed here were
re-implemented.

## 1. The protocol it speaks

The program is a Win32 client that downloads over HTTP with plain Winsock/WinINET
imports (`WS2_32`, `WININET` in the import table of the same binary).

Request template found as a format string (`.rdata`, `0x7abbe0`):

```
"%s %s HTTP/1.1\r\nHost: %s%s\r\nUser-Agent: %s\r\nAccept: %s\r\n..."
```

A single helper (function `0x5874a0`, `HTTPSession`) parses the answer: it looks
up `Content-Type`, `Transfer-Encoding`, `Content-Encoding`, and the length
fields, each case-insensitively (`"Content-Length"`, `"Content-Range"`,
`"If-Range"`, … see the string table entries at `0x7ae2xx`).

### Byte ranges

The four range forms the program can send (`.rdata` `0x7abe10`…`0x7abe68`):

| string | meaning |
| --- | --- |
| `Range: bytes=0-` | whole file from the start (probe / one connection) |
| `Range: bytes=0-%I64d` | first part, when the size is already known |
| `Range: bytes=%I64d-` | from an offset to the end |
| `Range: bytes=%I64d-%I64d` | one closed part of the file |

`If-Range` support and the resume messages in the string table show the resume
rules — the real ones are `"Cannot resume downloading the file:"`
(`0x78f8f0`, 1 code reference), `"Resume Download"` (`0x796d0c`),
`"Not enough memory to resume download."` (`0x79a020`) and `".IDM.resume"`
(`0x806dc4`). There is **no** `"does not support resume"` string in this build —
an earlier note in this file claimed one; that wording is this rebuild's own.

- a range answer of `206 Partial Content` means the file can be resumed and split;
- a plain `200` to a ranged request means the server cannot resume → one
  connection, start over.

**Implemented:** `engine.rs::probe` sends `bytes=0-`, reads `Content-Range`
`bytes 0-N/T` (fallback `Content-Length`), and `fetch_range` uses
`bytes=<offset>-<end>`.

## 2. Timeouts and restarts

Function `0x595410` is the transfer-state timer (the code that runs for every
connection several times a second). Two constants control it:

- `if (iVar10 < 0x1e) goto …` → **30 s** of silence before a connection counts as
  timed out (several such comparisons in the same function; `0x1e` = 30).
- the branch `((-(uint)(*(int *)(iVar10 + 0x14c) != 2) & 0xfffffef2) + 300)`
  yields **300 s** when the connection field at `+0x14c` equals 2 and **30 s**
  otherwise: a long wait while the server is still answering (connect/response),
  the short wait once data is flowing.

On a timeout the function restarts the connection and logs
`"Connection restarted because of timeout"`; the numbered variants sit at
`0x7ac53c` = `… (1)`, `0x7ac50c` = `… (2)`, `0x7ac458` = `… (3)`, so a
connection is restarted **3 times** before the download is marked failed. The
same three messages are referenced from `FUN_00595410` (`0x595410`), whose
references confirm the counter. One more rule lives here: when the restart
happens the part is rewound to the last good boundary and the tail is dropped —
string `"Truncate file, delete %ld bytes\n"` (`0x7ade34`, 2 references), used
from the timeout branch of `FUN_005ad2e0` (`0x5ad2e0`, state 6), where the
connection's committed position is kept in `+0xc89` and the number of
uncommitted attempts in `+0xc8a`.

**Implemented:** `engine::wait_seconds(state_two)` is that expression written out
(`0xfffffef2` read as the signed -270, plus 300), and `Config::default` takes its
two timeout values from it (`connect_timeout_s = wait_seconds(true)` = 300,
`idle_timeout_s = wait_seconds(false)` = 30), so the numbers in the Options
dialog come from the recovered formula instead of hard-coded literals. `ureq`'s
`timeout_read` is the per-read (silent-connection) limit; `timeout_connect` is
the long one; `worker_loop` retries a range up to `max_retries` times and prints
the same numbered line. `fetch_range` keeps a
*committed* position per part: a block is committed only once it is on disk in
full, and if the disk takes only part of a block it prints
`Truncate file, delete N bytes` and rewinds the part to the committed position,
so the retry rewrites that tail instead of trusting it. Bytes that arrived and
were written whole stay, which is why a timeout resumes where it stopped rather
than starting the part again. (The original truncates its own part file; this
rebuild rewinds a range inside one shared file instead, because truncating a file
other connections are still writing into would destroy their data.)

## 3. Connections

The options captions are resource strings at `0x890978`… (`"Default max. conn.
number"` `0x890978`, `"Max. connections number"` `0x890994`, `"Exceptions:"`
`0x8909b0`, `"Automatically start downloading"` `0x8909d0`). A resource string is
looked up by the dialog directly, so it carries no code reference — which is why
the earlier note had the wrong address for it.

### Per-server connection cap (`MCN`)

The real rule behind `"?AVCMaxConnNumbers@@"` is a small table filled from the
registry: `Software\DownloadManager\MCN\<scheme>://<host>` with a DWORD value
named `number`.

`FUN_00503180` (`0x503180`, 80 lines of pseudo-C) is the writer. It takes a
scheme number and a host string, maps the number to a prefix and formats
`"Software\\DownloadManager\\MCN\\%s%s"` — the format string sits at `0x79be14`
with one code reference — then `RegCreateKeyExA(…, 0xF003F)` and
`RegSetValueExA(hKey, "number", 0, REG_DWORD (4), &value, 4)`. The scheme table
it uses, in order:

| number | prefix |
| --- | --- |
| 0 | `ftp://` |
| 1 | `http://` |
| 2 | `https://` |
| 3 (fallback, and `mms`) | `mms://` |
| 4 | `rtmp://` |
| 5 | `rtmpt://` |

An earlier note in this file said "0 ftp, 1 http, 2 https, 3–5 the media
schemes"; the code's own order is the one above, and the prefix already carries
the `://`, which is why the format string is `%s%s` and not `%s://%s`.

The delete side is `FUN_00502ba0` (`0x502ba0`). It hashes the key it is given,
walks an in-memory list of `{name, hash}` entries comparing the text *after* the
first `/` (the host part) and the hash, drops the matching entry, then opens
`Software\DownloadManager\MCN` and calls `RegDeleteKeyA` with the
`<scheme>://<host>` name — the whole subkey goes, not one value. There is **no**
function at `0x507ba0`: that address falls inside `FUN_00507090`, so an earlier
note here that called it "the function that deletes the entry for a URL" was
wrong.

So the cap is *per host and per scheme*, and it is the number of connections
that host last tolerated.

The RTTI class `.?AVCMaxConnNumbers@@` (`0x871f9c`) is the list model behind the
connections drop-down, which is filled in code rather than from resources, and the
comparison `0x14 < param_1[0x32]` (20) appears in the timer at `0x595410`.

**Implemented:** `Config::server_connection_caps` is that table (key
`scheme://host`, value = cap) and `Config::connections_for(url)` takes
`min(max_connections, max_connections_per_server)` and cuts it further by the
host's own cap when one is known. `model::scheme_number` /`scheme_prefix` are the
number table above, and `model::scheme_host` builds the key the way `0x503180`
does (`prefix + host`, so an unknown scheme files under `mms://` too).
`Config::record_server_cap` / `forget_server_cap` are the write and delete sides;
the engine calls the first one whenever it had to cut a download's connections
for that host, so the number that worked is used from the start next time. The
Options dialog shows how many caps are remembered and has a `Forget` button for
them (`forget_all_server_caps`).

**Estimated:** the *default* value 8 and the *ceiling* 32 are the documented
behaviour of this program but no immediate constant for either was found in the
analysed code (the drop-down is filled at run time). This rebuild uses 8 and
clamps to 1..32 and says so in `mechanics.json` (`"estimated": true`).
**Implemented:** equal split of the file into N ranges (`engine.rs::split`),
one worker thread per range, `MIN_SPLIT` 256 KiB below which a single connection
is used (a value of this rebuild, not from the original).

## 4. Categories, folders and queues

`FUN_004cd490` (`0x4cd490`) builds the default category table of
`CIDMFoldersTree`. The masks are literal strings, verified one by one:
`0x786370` Video, `0x7863b8` Programs, `0x7863c0` Music, `0x7863e8` Documents,
`0x786404` Compressed. The table row built around each mask is
`{name, mask, path, rememberLastPath}`.

| category | mask (verbatim) |
| --- | --- |
| Video | `avi mpg mpe mpeg asf wmv mov qt rm mp4 flv m4v webm ogv ogg mkv ts tsv` |
| Programs | `exe msi` |
| Music | `mp3 wav wma mpa ram ra aac aif m4a tsa` |
| Documents | `doc pdf ppt pps docx pptx` |
| Compressed | `zip rar r0* r1* arj gz sit sitx sea ace bz2 7z` |
| General | (fallback category) |

The category table also carries the per-category keys `sites`, `forSiteOnly`
(`0x78621c`), `rememberLastPath`, `path`, `mask`, `ID`, and the queue names
`"Main download queue"` (`0x7907a0`) / `"Synchronization queue"` come from the
string table, with `Software\DownloadManager\Queue` as the registry root.

### The `ID` numbers (new this pass)

`FUN_004cd490` stamps each default category with its `ID`, and reads them back
per category key (`mask`, `pathW` with a fallback to `path`, `ID`, plus
`maxID` for the tree). The numbers, in the order the function creates them:

| category | `ID` |
| --- | --- |
| Compressed | 7 |
| Documents | 5 |
| Music | 2 |
| Programs | 1 |
| Video | 3 |
| General (fallback, no mask) | 0 |

**Implemented:** `Category::id` carries those numbers and
`default_categories` creates the categories in that same order, with `General`
last and empty-masked.

**Implemented:** `model::default_categories` uses those masks verbatim
(including the `r0*`/`r1*` wildcards), `category_for` picks the first matching
category, `folder_for` maps a category to its folder, and the queue names are
`Main download queue` / `Synchronization queue`.

## 5. List columns

The list column identifiers are in `.rdata`: `Order`, `Parent`, `Referer`,
`LastTry`, `TransferRate`, `Timeleft`, `Status`, `DateAdded`, plus the single
letter `Q` (queue) column. Their captions sit together at `0x796480`…`0x796700`:

```
"File Name"  "Size"  "Status"  "Transfer rate"  "Time left"  "Description"  "Q"
```

**Implemented:** the same seven columns in the same order, with the same
captions.

The same string block (`0x796480`, 420 bytes) also holds the whole toolbar,
verbatim and in order:

```
"Add URL"  "Resume"  "Stop"  "Stop All"  "Delete Co…"  "Options"
"Scheduler…"  "Start Queue"  "Stop Queue"  "Show drop target"  "Tell a Friend…"
"Save to"   "Do you really want to delete all completed downloads?"
```

**Implemented:** the toolbar uses those captions ("Delete" shortened on purpose
because this rebuild only removes the entry from the list). "Show drop target"
and "Tell a Friend…" are not reproduced: they belong to the Windows shell
integration and to a web service of the original.


## 6. Speed limit, scheduler and the rest

- `bUseSpeedLimiter` / class `.?AVCSpeedLimiter@@` (`0x872c00`) — the limiter is
  a global cap over all connections, off by default. `FUN_005c03c0`
  (`0x5c03c0`, 21 lines) saves it and `FUN_005c0440` (`0x5c0440`, 30 lines)
  loads it. The two names are string literals `bUseSpeedLimiter` at `0x7af308`
  (3 references, both functions) and `psnSpeedLimit` at `0x7af2f8` (3
  references, both functions). Save: when the settings field at `+0x18c` is set
  **and** the switch
  at `+0x1b8` is on, it writes the 4-byte DWORD `bUseSpeedLimiter` and then the
  8 bytes at `+0x180` under `psnSpeedLimit` with type 0 (`REG_NONE`);
  otherwise it calls `RegDeleteValueA` on **both** names. So the rule is
  "switch on → both values written, switch off → both deleted"; the *rate* is
  not part of the test, and a rate of 0 with the switch on is still written.
  (An earlier note here said the condition was `enable != 0 && rate != 0` — the
  second half was wrong.) Load: the switch value is read first into `+0x1b8`
  and marks the settings as loaded (`+0x18c = 1`); the 8-byte rate is read
  inside that branch only, so a stored rate whose switch is missing is ignored.

  ```text
  FUN_005c03c0  if (+0x18c != 0 && +0x1b8 != 0)
                    RegSetValueExA(hKey, "bUseSpeedLimiter", 0, 4,   &(+0x1b8), 4);
                    RegSetValueExA(hKey, "psnSpeedLimit",    0, 0,   &(+0x180), 8);
                else
                    RegDeleteValueA(hKey, "bUseSpeedLimiter");
                    RegDeleteValueA(hKey, "psnSpeedLimit");
  ```
  **Implemented:** `engine::SpeedLimiter`, a shared token bucket over all
  connections; `0` means off, and the value is 64-bit bytes per second like the
  original. `Config::saved_speed_limit` returns the pair the original writes
  (`None` = both deleted) and `Config::apply_saved_speed_limit` enforces the
  load order (switch first, rate only with it); `Config::save` stores no rate
  while the limiter is off, and `Config::effective_speed_limit` is what the
  engine is given. The Options dialog has the switch and the rate as separate
  controls, matching the two registry values.
- `Software\DownloadManager\Scheduler`, `%s\Scheduler\q_%s.dt` (`0x781b40`, two
  code references) — one schedule file per queue. `FUN_004a17d0` (`0x4a17d0`)
  writes it with `__wfopen(…, L"w+b")` as a *space separated list of decimal
  integers*; `FUN_004a2280` (`0x4a2280`) reads it back with
  `__wfopen(…, L"rb")` and walks the buffer calling `sscanf("%ld")` at every
  space, so a malformed field is simply skipped.
  **Implemented:** `model::Scheduler` (hour, minute, Sun..Sat flags, start queue,
  exit when done) checked once a second by `App::check_scheduler`, plus
  `model::dt_text` / `parse_dt_text` and `Config::write_queue_schedules`, which
  writes `Scheduler/q_1.dt` and `q_2.dt` in that format when the dialog closes,
  and `Config::read_queue_schedule`, which applies the file on start.
  **Estimated:** which integer means which day — the reader only ever treats the
  file as a set of longs, so this rebuild writes 0 Sunday … 6 Saturday in the
  order of its own day row.
- `"Automatically start downloading the following extensions"` with the default
  type list `3GP 7Z AAC … ZIP` — kept in `Config::auto_start_types`.

## 7. What this rebuild does differently

- **Browser and clipboard capture** are not reproduced: the original hooks the
  browser through a Win32 COM/BHO bridge. Adding one would mean a browser
  extension per platform.
- **Site grabber** and **media grabber** are not reproduced (they need recursive
  crawling and video-site specific extractors).
- **Dynamic splitting while running** (the original opens "optional connections"
  on a slow transfer) is replaced by a fixed equal split decided once, which is
  what the resume table then follows.
- Byte splitting uses 64 KiB reads (a value of this rebuild; the original's read
  size was not recovered).
- **When a server answers 429 ("too many connections")** this rebuild halves the
  number of connections for that download and continues from the bytes already
  received. The original handles the same situation through
  `.?AVCMaxConnNumbers@@` and its per-server connection cap; the exact retry
  policy was not recovered.
- The window keeps its own settings file and download list; the original writes
  to `Software\DownloadManager` in the registry.

## 8. The decompilation pass behind these rules

Every value in this file came from reading the original with the Deep tools:
`core_target_open` on `IDMan.exe`, then `native_strings_find` for the names,
messages and registry keys, then `native_function_pseudocode` on the functions
those strings point at. The functions read in full, with what they settled:

| function | what was read out of it |
| --- | --- |
| `0x595410` (`FUN_00595410`, 1,722 lines) | the transfer timer: `0x1e` (30 s) comparisons at lines 107, 412, 1356, 1369, 1512, 1627; the 300-or-30 s expression at line 469, which prints `… (3)` at 470 and gives up (`FUN_00589860(0)`); the `… (1)` and `… (2)` variants at 1514 and 109 |
| `0x5ad2e0` (`FUN_005ad2e0`, 407 lines) | the per-connection state machine: `case 4` (30 s gate, line 102), `case 6` (300-or-30 s gate line 119, `"Connection restarted because of timeout\n"` line 123, truncate lines 129–131), committed position `+0xc89`, uncommitted count `+0xc8a` |
| `0x503180` (`FUN_00503180`, 80 lines) | `MCN` writer: scheme table, `Software\DownloadManager\MCN\%s%s` (`0x79be14`), value `number`, type 4, 4 bytes |
| `0x502ba0` (`FUN_00502ba0`) | `MCN` delete: in-memory `{name, hash}` list, `RegDeleteKeyA` of the `<scheme>://<host>` subkey |
| `0x4cd490` (`FUN_004cd490`, 15 KB of pseudo-C) | the folder tree: `FoldersTree`, `Visiblity`, `AFD`, `QAUWA` = 10, `maxID`, the five literal masks, the `ID` numbers |
| `0x5c03c0` / `0x5c0440` | speed limiter save / load (the `+0x18c`, `+0x1b8`, `+0x180` fields above) |
| `0x4a17d0` / `0x4a2280` | the `q_<n>.dt` schedule file: write `w+b`, read `rb` with `sscanf("%ld")` per space-separated field |

No decompiled code was copied: only the table above — numbers, key names, formats
and branch conditions — was re-implemented, and each one is cited by address.

Three notes that were in this file before this pass turned out to be wrong and
are corrected in place:

1. the `MCN` scheme numbers (see §3 — the real table is 0/1/2/3/4/5 with `mms`
   as the fallback, and the format is `%s%s`);
2. `FUN_00507ba0` does not exist — `0x507ba0` is inside `FUN_00507090`, and the
   deletion is `FUN_00502ba0`;
3. the speed limiter is saved on the *switch*, not on `switch && rate != 0`.

Earlier corrections, kept for the record: the options captions are at `0x890978`
(not `0x890a00`); the category masks are at `0x786370`…`0x786404` (not
`0x786180`…`0x7862c0`); and there is no `"does not support resume"` string
anywhere in the image — that wording is this rebuild's own.

### What the build now does because of it

- **Learned per-server caps are real and persist.** When a download has to cut
  its connections for a host, `run()` files that number with
  `record_server_cap` (the `0x503180` write) and saves the settings; the next
  download from that `scheme://host` starts at the cap through
  `connections_for`. The Options dialog counts them and can forget them all.
- **The scheme table is code, not a comment.** `scheme_number`/`scheme_prefix`
  are the original's 0…5 table and `scheme_host` composes the key the same way,
  so a cap is filed per scheme *and* host exactly like the registry entry.
- **Speed limiter follows the original's storage rule.** Separate switch and
  rate; switch off ⇒ nothing is stored (the delete branch), switch on ⇒ both;
  loading reads the switch first, so a stray rate cannot throttle anything.
- **Timeouts come from the recovered expression** (`wait_seconds`), which is
  also what the Options dialog shows (300 s / 30 s).
- **Queue schedules are written in the original's file format**
  (`Scheduler/q_<n>.dt`, space-separated integers), and read back on start.

Still **not** recovered, and marked `estimated` in `mechanics.json`: the default
number of connections (8), the ceiling (32), the 64 KiB read size, the 256 KiB
minimum for splitting, the wait between restarts, the halving policy after a
429, and which number stands for which day in the schedule file.

### Run this pass

`cargo test` — 10 unit tests over the recovered rules (category IDs, `scheme://host`
keys, scheme numbers, learned caps, the two speed-limiter storage rules, the 30/
300 s wait, the schedule-file format, and a real write/read of `q_1.dt` on disk)
— all pass.

A range-capable local server (`--busy N` answers 429 to the first N range
requests), 64 MiB random file, source SHA-256
`b6b1fce5d34a2ccd32da09a50f25873da5ad7fdde7fe6bf4678b9f2c5ef0b41a`. Every row is
a finished download whose SHA-256 was compared with the source:

| test | result |
| --- | --- |
| 6 connections, whole file | 67,108,864 bytes, SHA-256 equal, 6 parts opened (`max_open` 6, 7 range requests) |
| server answers 429 to the first 4 range requests | halved 6→3→1, finished on 1 connection, bytes equal, and `server_connection_caps` gained `http://127.0.0.1:8902: 1` |
| second download from that host | started at 1 connection without asking for more (`1 used, 6 asked for`), bytes equal — the learned cap is applied |
| stop at 43.91 MB (`--stop-after 2`), then resume | completed, SHA-256 equal |

Screenshots refreshed with `--screenshot`: `shots/options.png` (the new
`Limits learned for servers` row and `Use the speed limiter` switch) and
`shots/scheduler.png`.

