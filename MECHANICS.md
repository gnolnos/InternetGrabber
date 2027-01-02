# MECHANICS — what the original program does, and where it says so

Everything below was read out of `IDMan.exe` (7,244,656 bytes, PE x86, SHA-256
`b5d1156c…0601b2`, target `t_b5d1156cf5c2`) with the Craft Anything tools.
Addresses are virtual addresses in the analysed image. No decompiled code was
copied: only values, formats, rules and dialog measurements were re-implemented.

"Rebuild" lines say what this program does with a finding. Everything marked
**estimated** is this rebuild's own choice.

## 1. Asking the server

- Request template: `"%s %s HTTP/1.1\r\nHost: %s%s\r\nUser-Agent: %s\r\nAccept: %s\r\n…"` (`0x7abbe0`).
- The answer is parsed by `0x5874a0` (Content-Type, Content-Encoding, length, range, ETag).
- Range forms, `0x7abe10`…`0x7abe68`: `bytes=0-`, `bytes=0-N`, `bytes=N-`, `bytes=N-M`.
- A `206` answer means the file can be resumed and shared out; a plain `200` means neither.

Rebuild: `engine.rs::open_first` sends `bytes=0-` (or the first missing byte), and
`reopen` sends `bytes=N-M`. A 416 answer (empty file) is asked again without a
range. Size, ETag and Last-Modified are kept; if one changed, the file starts over.

## 2. Timeouts and restarts

- `0x595410` (transfer timer) and `0x5ad2e0` (state per connection): **300 s**
  while connecting, **30 s** of silence while data flows (`0x1e`).
- Restart messages (1), (2), (3) at `0x7ac53c`, `0x7ac50c`, `0x7ac458`: **3** restarts.
- `"Truncate file, delete %ld bytes"` (`0x7ade34`): an unfinished tail isn't trusted.
- No wait between restarts: `0x5ad2e0` restarts the connection on the timer tick
  right after the timeout check, and neither it nor `0x595410` holds a sleep, a
  growing wait or a timer for one. The program has no "retry in N seconds" text
  either (searched `wait`, `waiting`, `delay`, `pause`). The 30 s and 300 s
  timeouts above are what space the tries out.
- The 30 s figure is one of two answers from one formula: `300`, lowered to
  `300 - 270` when the flag at `+0x14c` is 2, and `elapsed < 30` in states 1
  and 4 of the same function.

Rebuild: the same three numbers. A byte counts as downloaded only after it was
written to disk, so there is no doubtful tail. A connection that got data starts
counting its restarts from zero again. A restart waits one second, the timer's
step; the growing waits (2, 4, 8, 16 s) of an earlier version were removed to
match the original's immediate restart.

## 3. Connections

| rule | value | where |
| --- | --- | --- |
| default number | 8 | `0x502ee0`, used when `MaxConnectionsNumber` (`0x79bd94`) isn't in the registry; written by `0x5025c0` |
| ceiling | 32 (`0x20`) | `0x5c05f0` |
| one connection per missing | 10,240 bytes (`0x2800`), at most that → 1 | `0x5c05f0` |
| smallest stretch worth sharing | 23,363 bytes (`0x5b43`) | `0x564c10` |
| which stretch | the largest one missing | `0x55d5a0` |

The program shares a file out **while it downloads**: a connection that has
finished takes over part of the largest missing stretch (message "The file chunk
of connection %d is reassigned to connection %d.", `0x7a9c20`; more connections
on demand, `0x582ae0`; end position, `0x585fa0`).

Rebuild: `connections_for_size`, `claim` and `split` in `engine.rs`. The first
connection gets the whole file and every further one takes the second half of
the largest missing stretch, as the original does: at `0x5650fa` the new start is
the end of the stretch minus half of what is missing (a division by 2 through
`0x70cae0`). A second branch (`0x565080`) moves the start closer, to ten times
(received + `0x2da0`) bytes after the stretch's start, while the other connection
is still in an early state; it isn't reproduced.

Not reproduced: `0x55d420` first fetches the end of zip files (their directory),
and `0x5c05f0` lowers the number to 4 or 8 for some kinds of files behind a flag
whose meaning wasn't found.

### Exceptions per server (`MCN`)

`Software\DownloadManager\MCN\<scheme>://<host>`, DWORD `number`: read by
`0x502ee0`, written by `0x503180`, deleted by `0x502ba0`. This is the
**Exceptions** list of Options > Connection, which the person fills in (dialog
"Max. connections number for a server", with an asterisk as a wildcard).
Rebuild: `ServerLimit`, edited in the same place.

## 4. Categories

`0x4cd490` builds the default categories: name, mask, folder, sites, "only for
these sites" (`0x78621c`), "remember last path".

| category | ID | mask |
| --- | --- | --- |
| Compressed | 7 | `zip rar r0* r1* arj gz sit sitx sea ace bz2 7z` (`0x786404`) |
| Documents | 5 | `doc pdf ppt pps docx pptx` (`0x7863e8`) |
| Music | 2 | `mp3 wav wma mpa ram ra aac aif m4a tsa` (`0x7863c0`) |
| Programs | 1 | `exe msi` (`0x7863b8`) |
| Video | 3 | `avi mpg mpe mpeg asf wmv mov qt rm mp4 flv m4v webm ogv ogg mkv ts tsv` (`0x786370`) |
| General | 0 | everything else |

Rebuild: `model.rs::default_categories` and `category_for`.

## 5. Queues and the scheduler

- `Main download queue` (`0x7907a0`) and `Synchronization queue` are built in.
- **4** files at the same time for the built-in queues: `0x4a2280` sets it for IDs
  below 3; the dialog (`0x51fed0`) reads the person's number back, 0 becoming 1.
- `0x469f20` keeps a queue running: it starts files up to that number, leaves out
  files that failed too often, and lets finished files leave one-time queues but
  stay in periodic ones.
- `%s\Scheduler\q_%s.dt` (`0x4a17d0` writes, `0x4a2280` reads) is the list of the
  file IDs in the queue. The schedule itself is `%s\Scheduler\s_%s.dt`
  (`0x4a1200`, `0x52ceb0`).
- Schedule defaults (`0x52c9e0`): start **23:00**, stop **07:30**, all seven days
  (`0x7f`), and every switch off.
- "Number of retries for each file if downloading failed :" (`0x89a5e6`) is the
  person's own number, and the program stores no default for it: the queue key
  `Software\DownloadManager\Queue` holds only `FilesAtTheSameTime` and `queueID`,
  and the readers looked at (`0x52c9e0` for the scheduler, `0x5c0440` for the
  limiter) carry no such number. A running queue tries a failed file again from
  the beginning until it succeeds, as the program's own note says (`0x798b18`).

Rebuild: `Queue` in `model.rs`; `due`, `check_schedule` and `pump_queues` in
`app.rs`. Times are local time. A file is tried again 5 s after a failure, which
is this rebuild's own step. **Estimated:** 10 retries per file (the original
leaves the number to the person and keeps trying in a running queue), and a 30 s
countdown before the computer turns off.

## 6. Speed limiter

- "Maximum download speed for **one file**", in KBytes/sec (dialog 332), so each
  file has its own limit. Saved by `0x5c03c0` and loaded by `0x5c0440` as
  `bUseSpeedLimiter` and `psnSpeedLimit`; off by default.
- The speed for all files comes from `sls_maxSpeed` (`0x53bbf0` reads it,
  `0x53bd30` writes it), in KB; without one, or with 0 or less, it is **10 KB**
  (`0x2800` bytes).
- The per-file number has no fallback: `0x5c0440` copies `bUseSpeedLimiter` and
  `psnSpeedLimit` as they are, so a limit never set reads as **0**, and only the
  person's own number ever shows in dialog 332.

Rebuild: `Run::throttle` holds all connections of one file together under the
limit, and the first value is 10 KBytes/sec, the original's own default for the
all-files limit.

## 7. The list

- Columns in the original's order (`0x4cf370`): File Name, Date Added, Q, Size,
  Status, Time left, Transfer rate, Last Try Date, Description, Save To, Referer.
- Widths and visibility (`0x4ced30`): Date Added, Save To and Referer are hidden at
  first. The widths here are larger (**estimated**), because this font is.
- Time left: `%d sec`, `%d min %d sec`, `%ld hour(s) %d min` (`0x795f58`…`0x795f70`).
- Connection states: `Connecting...` (`0x798fac`), `Send GET...` (`0x798944`),
  `Receiving data...` (`0x798ec8`), `Disconnect.` (`0x798efc`).
- A narrow window (the original only scrolls sideways): File Name, Size, Status
  and Transfer rate stay, the other columns step aside, then the widths come
  down to what those four need. Nothing is saved, so a wide window shows every
  column again. This is this rebuild's own rule.

## 8. Dialogs

Controls are placed by the coordinates in the original's dialog resources, in
dialog units: `widgets.rs::Form` turns one unit into 1.72 by 1.86 pixels.

| dialog | size | resource |
| --- | --- | --- |
| Enter new address | 373 × 57 | 144 |
| Download File Info | 380 × 128 | 130 |
| Download progress | 353 × 250 | 103, with pages 341, 364, 365 |
| Download complete | 303 × 132 | 281 |
| File Properties | 318 × 246 | 135 |
| Batch download | 316 × 238 | 226 |
| Scheduler | 434 × 286 | 308, with pages 300, 307 |
| Speed Limiter settings | 302 × 89 | 332 |
| Confirm deletion | 278 × 86 | 338, 339 |
| Duplicate download link | 286 × 154 | 294 |
| Find file | 230 × 144 | 369 |

Options is one dialog here with six of the original's pages; browsers have their
own window (section 9), and its pages for dial-up, sounds and site logins have nothing to control here. Icons,
colours and longer texts are this rebuild's own.

On a window too small for a dialog the dialog keeps its proportions and shrinks
to fit (`Form::k`); the original lays its dialogs out at a fixed size and lets
them run off a small screen.

## 9. What differs

- Added: a grabber for one page at a time (`src/grab.rs`, menu Tasks → Grab a
  page…). It reads a web page, lists the files it links to and adds the ticked
  ones to the queue. This is this rebuild's own design; the original's grabber
  walks a whole site from a project window, and that and the `ts`→`mp4` joining
  are still not reproduced.
- Added (section 12): catching video and FLV as a browser plays it, and reading
  an FLV to say what it holds and whether it is whole. The reading follows the
  original's own checks; the catching is this rebuild's own design — a small
  proxy on the machine instead of the original's browser hook. Plain addresses
  (http) only: https arrives as a blind tunnel and is passed through untouched.
- Not reproduced: site grabber, RTMP streams (the original also knows
  `rtmp://`, `rtmpt://`, `mms://`), `ts`→`mp4` joining, FTP, dial-up,
  sounds, saved site logins, tray icon and drop target, download quotas,
  registration.
- Browser integration is this rebuild's own design, not the original's: one
  extension (`extension/`) for Chrome, Edge and Firefox that hands a download to
  the program through the browsers' native messaging. The program registers itself
  with the browsers at each start. People add the extension by hand; Firefox
  forgets it at close until Mozilla signs it. There is none for Safari.
- Added: dark mode, Vietnamese, and a list in one file on all three systems.
- Unfinished data is one `<name>.part` file next to the target; the original
  keeps it in a temporary folder.
- Passwords are kept only while the program is open.
- Reads are 64 KB (**estimated**).

## 10. Corrections to earlier versions of this file

- The default 8 and the ceiling 32 **are** in the code (section 3).
- `MCN` isn't learned by the program; the person fills it in.
- `q_%s.dt` holds file IDs, not days.
- Four files at a time, not one; 23:00 and all days, not 01:00 on weekdays.
- The speed limit is per file, not for everything together.
- There is no growing wait between restarts (section 2); the timeouts do the
  spacing. The per-file retry number is the person's, not a stored default
  (section 5).

## 11. Checks

`cargo test` runs the rules above, the engine against a small local server
(several connections, stop and resume, a changed file, broken connections, a busy
server, no ranges, no size, the speed limit, an existing file), the grabber
against a local page (relative and absolute links, `og:` media, entities,
duplicates, `mailto:` and `javascript:` dropped, a real read over HTTP), the FLV
reader against made-up files and one made by ffmpeg, the catching proxy against
a local server that serves video (the copy is byte for byte the same, and a file
that is cut short is reported as such), and `uitest.rs`, which clicks through the
program like a person: add, pause, resume, queue, scheduler, delete, restart,
catching on and off.

`--selftest <link>` downloads without a window. `--screenshot <file.png>` draws
the window with sample entries; `--dialog <name>` opens a dialog in it.
Setting `INTERNETGRABBER_HOME` keeps the settings and the list in another folder.
`--flv <file>` says what an FLV holds and whether it is whole. `--catch-test
<seconds>` runs the catching proxy on its own, so it can be tried without a
browser: it prints the address, waits, and lists what it kept.

## 12. Catching video and FLV

The original sees video because its browser add-on tells it what the page is
playing, and its own right-click entries read "Download FLV video with IDM",
"Download last requested FLV video" and "Choose from 10 last requested FLV
videos". It keeps the ten most recent ones for those entries. This rebuild does
not put anything in the browser: it offers a small proxy on the machine
(127.0.0.1, **8090** — **estimated**), and whatever comes back with a video
name is copied to `<download folder>/FLV` and listed in the window.

What counts as a video, from the original's data: the names `video/flv` and
`video/x-flv`, and the ending `.flv` (its list of media endings at 0x77bb40
holds `FLV` as well). Only plain http is looked into: a browser's https
requests arrive as `CONNECT` tunnels, which are passed through untouched and
counted, not copied (**estimated** as a limit, not a choice of the original,
which sees https through its add-on).

Reading the file follows the original's checks, in `0x59e6f0` and the two
functions it calls:

| what | value | where |
| --- | --- | --- |
| first three bytes | `FLV` | `0x59e570`, compared with the text at 0x779aa4 |
| first tag starts at | 13 bytes | `0x59e570` (`mov esi,0xd`): 9-byte header plus 4 |
| tag header | 11 bytes | `0x59e570` (`push 0xb`) |
| the tag that carries the metadata | 18 | `0x59e570` (`cmp [esp+0x24],0x12`) |
| metadata looked for only in the first | 5 242 880 bytes | `0x59e570` (`cmp esi,0x500000`) |
| a metadata block bigger than this is skipped | 512 000 bytes | `0x59e360` (`cmp edi,0x7d000`) |
| names read out of it | `onMetaData`, `duration`, `isLive` | `0x59e360`, texts 0x7acd0c, 0x785868, 0x7acd04 |
| seconds to milliseconds | × 1000 | `0x59e6f0` (`fmul qword 0x781df8` = 1000.0) |
| zero length | counts as whole | `0x59e6f0` (`fcom` with 0x77bca8 = 0.0) |
| otherwise the last timestamp must reach | the length minus its hundredth | `0x59e6f0` (divide by 100 through 0x51eb851f and `shr 4`) |

The last timestamp is read from the end of the file (`0x59c880`), not guessed
from the size. The size on disk must first equal the expected end, or the file
is not whole whatever its timestamps say (`0x59e6f0`, before it reads
anything). That is exactly the message `Duration==lastTimeStamp, seems the flv
file is comlete.`, which fires when the two agree to within one percent.

What one video shows in the window: the name, the picture and sound format
with the size of the picture, the length, the size on disk, and whether it is
whole, missing a part, or still arriving. Picking one explains it in a line
below the list, including how much is missing, and offers to fetch it again
properly through the queue — the original's "download this video" in reverse.

The window lists the newest **40** catches (**estimated**; the original stops
at ten because its list sits in a browser menu) and keeps the files.

Not reproduced here: `rtmp://`, `rtmpt://` and `mms://`, which the original
knows by name, and any look inside https.

## Talking to a browser

The original reaches browsers through its own add-on plus a program that both
sides trust. The same is built here, without the original's binary: an
extension (MV3, one code base for Chromium and Firefox) and the program itself
acting as the native messaging host.

The wire is the browser's own: a 4-byte little-endian length, then that many
bytes of JSON, both ways. The program is started by the browser, reads messages
until the browser closes the pipe, and exits. Nothing is left behind: no daemon,
no port, no socket.

| what | value | where |
| --- | --- | --- |
| host name both sides use | `org.internetgrabber.app` | `src/bridge.rs` `HOST` |
| largest message accepted | 16 MiB | `src/bridge.rs` `LONGEST` |
| the extension's Chromium id | `fihmmpnjnjdpbifindpljjkgdlmlbeef` | `src/bridge.rs` `CHROMIUM_ORIGIN`, and the manifest's `key` hashes to it |
| the extension's Firefox id | `internetgrabber@extension.local` | `src/bridge.rs` `FIREFOX_ID`, manifest `browser_specific_settings` |
| who may talk to it (Chromium) | only that origin, by the argument the browser passes first | `src/bridge.rs` `started_by` |
| who may talk to it (Firefox) | only that id, by the browser's second argument | same |
| messages the program answers | `hello`, `add` | `src/bridge.rs` `answer`; anything else is refused |
| what it answers | `ok`, `types` (the endings it handles by itself), `version` | `src/bridge.rs` `serve` |

Links from the browser are written to `incoming` in the settings folder, one
file per message, readable only by this user, and taken (and deleted) by the
open window on its next frame. If no window is open, the host starts one and
hands the file to it — the browser's own process group is left behind with
`DETACHED_PROCESS`-style breakaway so the browser closing cannot take the
window down with it.

The extension side: a download the browser is about to make is held at
`downloads.onDeterminingFilename` (Chromium) or paused at `downloads.onCreated`
(Firefox, which has no such hook), and only taken when its ending is in the
program's own list — the same `text/html|htm|…`-style patterns IDM keeps in its
"automatically start downloading" list. The extension asks the program once for
that list and keeps it, so the decision is the program's, not the extension's.

| what | value | where |
| --- | --- | --- |
| links taken from one page at once | 5000 | `extension/background.js`, `slice(0, 5000)` |
| addresses a form asked for, remembered | 200 | `extension/background.js`, `posted.size > 200` |
| oldest Chromium that loads it | 121.0 | `extension/manifest.json` `minimum_chrome_version` |
| oldest Firefox that loads it | 128.0 | `extension/manifest.json` `strict_min_version` |
| release number shared by program and extension | 0.3.0 | `Cargo.toml`, `extension/manifest.json`, checked by `src/bridge.rs` test |

Verified, not assumed: the extension loads in a real Chromium (Edge 159 on this
machine), its worker starts, `sendNativeMessage` reaches the program and comes
back with `ok` and the type list, a `.zip` download is stopped in the browser
and arrives in the program with its name and the page it came from, and a
`.txt` the program does not want is downloaded by the browser as usual. The
checks live in `selftest/` and run with `node selftest/extension-sim.js` (the
extension's decisions against a stand-in browser), `node selftest/edge-load.js`
(a real browser) and `python selftest/bridge.py` (the program's side of the
wire).

Not reproduced: the original's `.crx`/`.xpi` packaging and its own signing, so
the extension is loaded unpacked by hand — browsers forbid a program from
installing one. Firefox also forgets an unsigned temporary add-on when it
closes. There is no Safari extension.

Still unverified, and how far the estimate goes:

- Chrome, Brave, Vivaldi and Firefox were not installed on the machine the
  checks ran on, so only Edge was seen loading the extension. Their install
  steps are the same screen, and the registry entries for all of them are
  written and were read back, but no run has confirmed them.
- macOS and Linux registration paths (`~/Library/Application Support/...`,
  `~/.config/...`, `~/.mozilla/native-messaging-hosts`) come from the browsers'
  documented layouts; no Mac or Linux machine was available to try them.
- Firefox's branch (`downloads.onCreated` plus a pause) was only exercised
  against the stand-in browser, never a real Firefox.
- In a headless browser, a download started by the page after another download
  was cancelled is refused by the browser itself ("multiple automatic
  downloads"), and telling the headless browser where to save takes downloads
  past the extension's hook. The real-browser check works around both, so it
  says nothing about those two headless-only behaviours.

