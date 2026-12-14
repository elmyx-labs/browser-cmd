# Measured

The README says that every command comes back, that a browser nobody uses stops by itself, that several
agents share one daemon without meeting, and that an action prints only what changed. This page puts a
number on each, from a script anyone can run on their own machine against local pages only.

Each measurement exists because of a complaint people have about browser tools for agents:

- a command that never returns when a tab is stuck (agent-browser issues #1713 and #2540);
- daemons and browser processes left running and adding up over a day of use (playwright-cli issue #460);
- two agents acting in one browser;
- how much text every step puts in front of the model.

No other tool was run here, and nothing below is a comparison.

## Run it

```sh
cargo build --release --locked
bench/measure.sh target/release/browser-cmd
```

The script builds nothing. It needs Google Chrome, as browser-cmd does, and `python3`, which serves the
fixture pages (`bench/serve.py`), takes the sub-second timings and finds two free ports. It makes a
temporary directory and uses it as `HOME`, as the Chrome profile and as the workspaces, runs headless on
two loopback addresses of its own with named sessions, and contacts nothing but its own fixture server.
It ends its two daemons with `browser-cmd stop`, kills only its fixture server, by process id, and exits
1 if a daemon or Chrome process of the run is still alive. A run takes six to seven minutes, most of it
the stuck tabs and the paced clicks. `KEEP=1` leaves the temporary directory, with every command's output
and the daemon logs, and prints where it is; `RUNS`, `COMMANDS` and `IDLE` change the 50 runs, the 200
commands and the 5 idle seconds.

Processes are counted from `ps` by the two things only this run has: the daemon's `--serve ADDRESS` and
the temporary profile path on Chrome's command lines.

The pages, written by the script each time and the same on every run:

| page | what it is | HTML |
|---|---|---:|
| small | a form: four fields, a select, a checkbox, two buttons | 510 bytes |
| article | 200 paragraphs of 60 words under 20 headings, a link in each | 104 KB |
| table | 500 rows of five columns, a link in each row | 42 KB |
| stuck | a heading and a button; with `?block`, its script loops forever 3 s after load | |
| never | a heading and a button, in a response the server never finishes | |

Every page of the first three also has a field named Note and a button named Mark that changes one line.

## One run

`browser-cmd 0.2.0+3a8a186a76`, built with `cargo build --release --locked` (rustc 1.100.0), Google
Chrome 151.0.7922.72 headless, macOS 27.2.1 on an Apple M4 Max (16 cores, 64 GB). The fourth of five runs
on that machine; [how much they differ](#from-run-to-run) is below.

### Output per step

Bytes of stdout (approximate tokens, bytes/4).

| page | HTML source | navigate | click (diff) | type (diff) | snapshot | snapshot full | text |
|---|---:|---:|---:|---:|---:|---:|---:|
| small | 510 | 423 (~106) | 184 (~46) | 212 (~53) | 363 (~91) | 735 (~184) | 181 (~45) |
| article | 103938 | 7316 (~1829) | 213 (~53) | 248 (~62) | 12518 (~3130) | 12445 (~3111) | 16655 (~4164) |
| table | 42214 | 12457 (~3114) | 211 (~53) | 239 (~60) | 12488 (~3122) | 12547 (~3137) | 16653 (~4163) |

The token figure is bytes divided by four, an approximation; a real tokenizer gives another number, and
refs such as `@ebx3.198` cost more than prose of the same length.

What an agent pays per step is the `click` and `type` columns: an action on a page already shown prints
about 200 bytes whatever the size of the page, here the changed line and a count of the controls left
out. The first `navigate` prints the controls and headings: all of them on the small page and the article
(202 links, 7.3 KB), and the first 12 KB of 16 KB on the table, with a line saying it was cut. `snapshot`
adds each link's address and `snapshot full` everything readable; both stop near 12 KB, save the whole
tree under `.browser-cmd/` and say where (the article's full tree is 108 KB). `text` prints the first
16 KiB and saves the rest the same way (the article's text is 98 KB). So no single answer on these pages
is larger than about 16.7 KB, roughly 4,200 tokens, and a long page costs a second command, not a longer
answer.

### Command latency

50 runs each on the small page, warm daemon, one process per command.

| command | median ms | p95 ms | max ms | failed |
|---|---:|---:|---:|---:|
| `eval 1` | 5 | 6 | 8 | 0 |
| `snapshot` | 6 | 7 | 8 | 0 |
| `snapshot full` | 6 | 11 | 11 | 0 |
| `text` | 5 | 7 | 8 | 0 |
| `click Mark` | 2242 | 4447 | 4850 | 0 |

A read costs a process start and one round trip to the daemon: 5 ms. A click costs two to five seconds,
and that is the tempo of the hand, not the daemon: the pointer travels to the button, pauses as a person
does, and the page is given time to settle. On a second daemon started with `BROWSER_CMD_PACE=0` the same
50 clicks have a median of 220 ms and a p95 of 231 ms (the table at the end). Someone who does not need
the page to see a person's timing can set that; the default trades about two seconds a click for it.
`navigate` to a local page that is already loaded takes 1.1 s, almost all of it waiting for the page to
go quiet.

### Many commands, three workspaces at once

200 commands (`navigate`, `tab new`, `snapshot`, `click`, `text`, `eval`, `tab list`) from three
processes running at the same time, each in a directory of its own with `BROWSER_CMD_WORKSPACE` set to it
and no session named, each on its own page.

| measure | value |
|---|---:|
| commands run, failed | 200, 0 |
| wall time, s | 51 |
| daemon processes at the end | 1 |
| Chrome browser processes at the end | 1 |
| all Chrome processes at the end (browser, GPU, utilities, a renderer per tab) | 24 |
| daemon resident memory, MB: after the run's first command, after the three pages above, before these commands, after them | 6, 140, 20, 143 |
| Chrome resident memory, all its processes summed, MB | 3608 |
| own tabs listed by each workspace at the end | 4 4 4 |
| lines of any workspace's output naming another workspace's page | 0 |

One daemon and one Chrome served all of it, together with the 270 commands of the sections before, and
the number of processes follows the number of open tabs (17 here), not the number of commands. Each
workspace's `tab list` showed its own four tabs with their addresses and the others' only as a count
with session names, and none of the 200 answers named another workspace's page.

The daemon is 6 MB after its first command. Reading a large page takes it to about 140 MB: one
`navigate` to the 500-row table does that by itself, and repeating commands on the page adds nothing
measurable. Some runs gave most of it back within two minutes (20 MB in this one) and others none. Chrome's 3.6 GB is
resident memory summed over its 24 processes, which counts the pages they share once for each; it is the
cost of 17 open tabs in a headless Chrome, and `close` ends a session's tabs.

### Stuck tab

Each command of the first five rows is the first one on a tab of its own, in a session of its own, whose
main thread has blocked for good one second before.

| page | command | wall s | exit | what it said |
|---|---|---:|---:|---|
| main thread blocked | `snapshot` | 23.53 | 1 | status=unknown kind=unacknowledged |
| main thread blocked | `click Press` | 23.53 | 1 | status=unknown kind=unacknowledged |
| main thread blocked | `text` | 23.53 | 1 | status=unknown kind=unacknowledged |
| main thread blocked | `eval document.title` | 23.53 | 1 | status=unknown kind=unacknowledged |
| healthy until the command | `eval for(;;){}` | 23.53 | 1 | status=unknown kind=unacknowledged |
| document never finishes loading | `navigate` | 4.20 | 0 | Navigated. [warning] page kept changing; settled after 4.0 s cap |
| document never finishes loading | `snapshot` | 0.01 | 0 | answered |
| document never finishes loading | `click Press` | 5.27 | 0 | Clicked. [warning] page kept changing; settled after 4.0 s cap |
| document never finishes loading | `text` | 0.01 | 0 | answered |
| document never finishes loading | `eval document.readyState` | 0.01 | 0 | answered |
| another session's tab, while the first row waited | `eval document.title` | 0.01 | 0 | answered |
| another session's tab, while the first row waited | `click Mark` | 1.88 | 0 | Clicked. |
| the stuck session, right after the first row | `navigate` | 1.13 | 0 | Navigated. |

The whole answer of the first row, stdout then stderr:

```
Error: outcome unknown: Page.getFrameTree was sent to the browser and never answered. If this was an action it may have taken effect — look at the page before repeating it
The tab stopped answering and was closed; the next command opens a fresh tab, so navigate to the page again or take another route.
browser-cmd: Error: outcome unknown: Page.getFrameTree was sent to the browser and never answered. If this was an action it may have taken effect — look at the page before repeating it
The tab stopped answering and was closed; the next command opens a fresh tab, so navigate to the page again or take another route.
browser-cmd: command=snapshot status=unknown kind=unacknowledged
browser-cmd: outcome unknown: snapshot was sent to the browser and never answered. If this was an action it may have taken effect — look at the page before repeating it
```

A command on a tab whose script never yields returns after 23.5 s with exit status 1 and says the
outcome is unknown; that is the README's "about half a minute". The stuck tab is closed with whatever
was on it, so a form half filled in there is gone, and the session's next command works at once in a
fresh tab. Other sessions do not wait: a read on another tab answered in 10 ms while the stuck command
was still pending, and a click took a click's usual time. A second command in the same session would
wait its turn behind the stuck one.

A document whose response never ends is not a stuck tab. `navigate` and `click` give the page four
seconds to go quiet, say that it did not, and print what is there; reads answer at once, and the state
says `Document: loading`.

### Start, idle stop and what is left behind

Process counts are: daemons, Chrome browser processes, all Chrome processes of this run.

| measure | value |
|---|---:|
| first `navigate`, cold (daemon and Chrome start on a new profile), s, exit | 1.80 0 |
| the same `navigate` again, warm, s, exit | 1.08 0 |
| processes before the first command | 0 0 0 |
| processes after every measurement above | 1 1 26 |
| processes after `stop`, and seconds until they were gone | 0 0 0, 0 |
| second daemon on the same profile, `BROWSER_CMD_STOP_IDLE_SECS=5`: first `navigate`, s, exit | 1.79 0 |
| 50 `click Mark` on it, started with `BROWSER_CMD_PACE=0`: median, p95, max ms, failed | 220 231 239 0 |
| its processes after those commands | 1 1 9 |
| seconds after its last answer until no process of it was left (polled each second) | 5 |
| next `navigate` after it stopped itself, s, exit | 1.68 0 |
| its processes after that command | 1 1 6 |
| its processes after `stop`, and seconds until they were gone | 0 0 0, 0 |

The first command on a machine where nothing is running answers in 1.8 s, of which 1.1 s is the
navigation itself, so starting the daemon and Chrome costs about 0.7 s. After `stop` returns, no process
of the run is left, the five closed stuck tabs' renderers included. A daemon told to stop after 5 idle
seconds was gone with its Chrome 5 s after its last answer, and the next command started both again in
1.7 s. The idle time is counted from the arrival of the last command. By default a daemon with a
headless Chrome of its own stops after 15 minutes without a command, so what a day of such use leaves
behind is at most one daemon and one Chrome for each `BROWSER_CMD_ADDR` used in the last quarter of an hour.

## From run to run

Five runs on the machine above, one after another, four with `sh` (bash in POSIX mode) and one with `dash`.

| number | over five runs |
|---|---|
| output sizes | the same to the byte |
| stuck-tab commands | 23.53 to 23.63 s, every one exit 1 and `status=unknown` |
| reads (`eval`, `snapshot`, `text`), median | 3 to 6 ms; p95 4 to 11 ms |
| `click Mark` at the default pace | median 2156 to 2684 ms, p95 3927 to 4799 ms, max 4850 to 5531 ms |
| `click Mark` at `BROWSER_CMD_PACE=0` (four runs) | median 218 to 220 ms, p95 227 to 231 ms |
| 200 commands | 46 to 56 s, no failure, 1 daemon, 1 browser, 24 Chrome processes every time |
| daemon memory after the 200 commands | 137 to 154 MB |
| Chrome memory, summed | 2.4 to 4.0 GB |
| cold first command | 1.69 to 1.89 s; warm 1.08 s every time |
| click on the never-loading page | 5.27 to 7.11 s |
| idle stop at 5 s | 5 s in four runs; 10 s in the first, which had two `navigate` commands where the script now has the clicks, and which three further tries of that sequence did not repeat (4.1 s each) |
| processes left after `stop` | none in any run |

The click times vary because the pauses of the hand are drawn at random; everything that does not
involve them is steady to a few milliseconds. Chrome's summed memory is the least steady number and the
one that says least.

## What was not measured

- A headed browser, a person's own Chrome (`BROWSER_CMD_CHROME=mine`) and Linux or Windows: every number
  is from headless Chrome on one Mac.
- Public sites. Local pages have no network latency, no third-party scripts and no consent banners, so
  real navigations are slower and real pages larger than the fixtures; the limits on one answer (about
  12 KB of tree, 16 KiB of text) are the same.
- A daemon killed outright (`kill -9`), a crashed Chrome, or a machine that sleeps. The process counts
  are for daemons that stopped by `stop` or by being idle.
- A whole day of use. 200 commands show that processes follow tabs and not commands; they do not show
  hours of pages opening and closing.
- The default 15 minutes of idle time: the script sets it to 5 s.
