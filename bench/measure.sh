#!/bin/sh
# Measures what README.md claims of browser-cmd, on local fixture pages: bench/measure.sh path/to/browser-cmd
# Needs python3 (the fixture server in serve.py, sub-second timing, a free port) and Google Chrome.
# Runs headless with its own HOME, profile, daemon address and sessions under a temporary directory,
# stops only the daemons it started and prints Markdown tables. docs/measured.md explains each number.
# KEEP=1 leaves the temporary directory (every command's output, the daemon logs) and names it.
set -u

[ $# -eq 1 ] && [ -x "$1" ] || { echo "usage: $0 path/to/browser-cmd" >&2; exit 2; }
command -v python3 >/dev/null || { echo "$0: python3 is needed for the fixture server and timing" >&2; exit 2; }
BIN=$(cd "$(dirname "$1")" && pwd -P)/$(basename "$1")
HERE=$(cd "$(dirname "$0")" && pwd -P)
TMP=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/browser-cmd-measure.XXXXXX")" && pwd -P)
WWW=$TMP/www OUT=$TMP/out PROFILE=$TMP/profile
mkdir -p "$WWW" "$OUT" "$TMP/home" "$TMP/ws" "$TMP/w1" "$TMP/w2" "$TMP/w3"

RUNS=${RUNS:-50}      # runs per command for the latency table
COMMANDS=${COMMANDS:-200}   # commands over the three workspaces
IDLE=${IDLE:-5}       # BROWSER_CMD_STOP_IDLE_SECS for the idle stop

free_port() { python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])'; }
ADDR=127.0.0.1:$(free_port)
IDLE_ADDR=127.0.0.1:$(free_port)

export HOME="$TMP/home" BROWSER_CMD_PROFILE="$PROFILE" BROWSER_CMD_ADDR="$ADDR" BROWSER_CMD_HEADLESS=1
export BROWSER_CMD_WORKSPACE="$TMP/ws" BROWSER_CMD_SESSION=bench BROWSER_CMD_NO_TRACE=1
unset BROWSER_CMD_CHROME BROWSER_CMD_CDP BROWSER_CMD_STOP_IDLE_SECS BROWSER_CMD_RPC_SECS BROWSER_CMD_IDLE_SECS \
    BROWSER_CMD_JSON BROWSER_CMD_BRIEF BROWSER_CMD_PACE BROWSER_CMD_RPC_TOKEN BROWSER_CMD_NO_SPAWN
cd "$TMP/ws" || exit 1

# "DAEMONS BROWSERS CHROME_PROCESSES DAEMON_RSS_KB CHROME_RSS_KB" of the daemon at $1 and the Chrome on our profile.
processes() {
    ps -axo pid=,rss=,command= | SERVE=" --serve $1" DIR="$PROFILE" awk '
        { at = index($0, ENVIRON["SERVE"]) }
        at && at + length(ENVIRON["SERVE"]) == length($0) + 1 { daemons++; daemon_rss += $2; next }
        index($0, ENVIRON["DIR"]) { chrome++; chrome_rss += $2
            if (index($0, "--user-data-dir=" ENVIRON["DIR"]) && !index($0, " --type=")) browsers++ }
        END { printf "%d %d %d %d %d\n", daemons, browsers, chrome, daemon_rss, chrome_rss }'
}
counts() { processes "$1" | cut -d' ' -f1-3; }
# Seconds until neither the daemon at $1 nor its Chrome has a process, or "over N" after $2 seconds.
gone_after() {
    waited=0
    until [ "$(counts "$1")" = "0 0 0" ]; do
        [ "$waited" -ge "$2" ] && { echo "over $2"; return; }
        sleep 1; waited=$((waited + 1))
    done
    echo "$waited"
}

cleanup() {
    trap - EXIT INT TERM
    for addr in "$ADDR" "$IDLE_ADDR"; do
        [ "$(counts "$addr")" = "0 0 0" ] || BROWSER_CMD_ADDR=$addr "$BIN" stop >/dev/null 2>&1
    done
    [ -n "${SERVER:-}" ] && kill "$SERVER" 2>/dev/null
    wait 2>/dev/null
    if [ -n "${KEEP:-}" ]; then echo "kept: $TMP"; else rm -rf "$TMP"; fi
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# timed FILE COMMAND…: stdout to FILE, stderr to FILE.err; prints "SECONDS STATUS".
timed() {
    python3 -c 'import subprocess, sys, time
start = time.monotonic()
status = subprocess.run(sys.argv[2:], stdout=open(sys.argv[1], "wb"), stderr=open(sys.argv[1] + ".err", "wb")).returncode
print("%.2f %d" % (time.monotonic() - start, status))' "$@"
}
# repeated N COMMAND…: prints "MEDIAN_MS P95_MS MAX_MS FAILURES"; p95 is the nearest rank.
repeated() {
    python3 -c 'import math, subprocess, sys, time
n, times, failures = int(sys.argv[1]), [], 0
for _ in range(n):
    start = time.monotonic()
    failures += subprocess.run(sys.argv[2:], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode != 0
    times.append((time.monotonic() - start) * 1000)
times.sort()
print("%.0f %.0f %.0f %d" % (times[n // 2] if n % 2 else (times[n // 2 - 1] + times[n // 2]) / 2,
                             times[math.ceil(0.95 * n) - 1], times[-1], failures))' "$@"
}
bytes() { wc -c <"$1" | tr -d ' '; }
size() { b=$(bytes "$1"); echo "$b (~$(((b + 2) / 4)))"; }

# Fixtures. Every page has a field named Note and a button named Mark that changes one line.
controls='<p><input aria-label="Note"> <button onclick="s.textContent = &quot;Marked &quot; + ++n">Mark</button></p>
<p id="s">Not marked</p><script>n = 0; s = document.getElementById("s")</script>'
cat >"$WWW/small.html" <<EOF
<!doctype html><title>Small form</title><h1>Sign up</h1>
$controls
<form onsubmit="return false"><label>Name <input name="name"></label> <label>Email <input type="email"></label>
<label>Plan <select><option>Free<option>Team<option>Company</select></label>
<label><input type="checkbox"> I agree</label> <button>Send</button></form>
EOF
{
    echo "<!doctype html><title>Long article</title><h1>A long article</h1>"
    echo "$controls"
    awk 'BEGIN { for (p = 1; p <= 200; p++) {
        if (p % 10 == 1) printf "<h2>Section %d</h2>\n", (p + 9) / 10
        printf "<p>"
        for (w = 1; w <= 60; w++) printf "word%d ", (p * 31 + w * 7) % 997
        printf "<a href=\"#ref%d\">reference %d</a>.</p>\n", p, p } }'
} >"$WWW/article.html"
{
    echo "<!doctype html><title>Large table</title><h1>Listing</h1>"
    echo "$controls"
    echo "<table><tr><th>Id<th>Name<th>Price<th>Stock<th>Open</tr>"
    awk 'BEGIN { for (r = 1; r <= 500; r++)
        printf "<tr><td>%d<td>Item %d<td>%d.%02d<td>%d<td><a href=\"#item%d\">Open item %d</a></tr>\n",
            r, r, (r * 37) % 500, (r * 13) % 100, (r * 7) % 90, r, r }'
    echo "</table>"
} >"$WWW/table.html"
cat >"$WWW/stuck.html" <<'EOF'
<!doctype html><title>Stuck</title><h1>Stuck page</h1><button onclick="this.textContent = 'Pressed'">Press</button>
<script>if (location.search === "?block") addEventListener("load", () => setTimeout(() => { for (;;) {} }, 3000))</script>
EOF

python3 "$HERE/serve.py" "$WWW" "$TMP/port" &
SERVER=$!
until [ -s "$TMP/port" ]; do kill -0 "$SERVER" 2>/dev/null || { echo "$0: the fixture server did not start" >&2; exit 1; }; sleep 1; done
URL=http://127.0.0.1:$(cat "$TMP/port")

before=$(counts "$ADDR")

# Cold start on a fresh profile, then the same command warm.
cold=$(timed "$OUT/cold" "$BIN" navigate "$URL/small.html")
warm=$(timed "$OUT/warm" "$BIN" navigate "$URL/small.html")
[ "${cold#* }" = 0 ] || { echo "$0: the first command failed:" >&2; cat "$OUT/cold" "$OUT/cold.err" >&2; exit 1; }
daemon_mb() { echo $(($(processes "$ADDR" | cut -d' ' -f4) / 1024)); }
rss_first=$(daemon_mb)
chrome=$("$BIN" cdp Browser.getVersion | sed -n 's/.*"product": "\(.*\)",*/\1/p')

echo "browser-cmd $("$BIN" --version | sed 's/^browser-cmd //'), $chrome headless, $(uname -srm), fixtures served by python3 on loopback"
echo
echo "### Output per step"
echo
echo "Bytes of stdout (approximate tokens, bytes/4)."
echo
echo "| page | HTML source | navigate | click (diff) | type (diff) | snapshot | snapshot full | text |"
echo "|---|---:|---:|---:|---:|---:|---:|---:|"
for page in small article table; do
    export BROWSER_CMD_SESSION="size-$page"
    "$BIN" navigate "$URL/$page.html" >"$OUT/$page.navigate" 2>&1
    ref=$(sed -n 's/.*textbox "Note" \(@[^ ]*\).*/\1/p' "$OUT/$page.navigate" | head -n 1)
    "$BIN" click Mark >"$OUT/$page.click" 2>&1
    "$BIN" type "$ref" hello >"$OUT/$page.type" 2>&1
    "$BIN" snapshot >"$OUT/$page.snapshot" 2>&1
    "$BIN" snapshot full >"$OUT/$page.full" 2>&1
    "$BIN" text >"$OUT/$page.text" 2>&1
    echo "| $page | $(bytes "$WWW/$page.html") | $(size "$OUT/$page.navigate") | $(size "$OUT/$page.click") | $(size "$OUT/$page.type") | $(size "$OUT/$page.snapshot") | $(size "$OUT/$page.full") | $(size "$OUT/$page.text") |"
done
rss_pages=$(daemon_mb)

echo
echo "### Command latency"
echo
echo "$RUNS runs each on the small page, warm daemon, one process per command."
echo
echo "| command | median ms | p95 ms | max ms | failed |"
echo "|---|---:|---:|---:|---:|"
export BROWSER_CMD_SESSION=latency
"$BIN" navigate "$URL/small.html" >/dev/null 2>&1
for command in "eval 1" "snapshot" "snapshot full" "text" "click Mark"; do
    # shellcheck disable=SC2086
    set -- $(repeated "$RUNS" "$BIN" $command)
    echo "| \`$command\` | $1 | $2 | $3 | $4 |"
done

# Three workspaces at once, each named only by its directory.
worker() {
    export BROWSER_CMD_WORKSPACE="$TMP/w$1"
    unset BROWSER_CMD_SESSION
    cd "$TMP/w$1" || exit 1
    case $1 in 1) page=small ;; 2) page=article ;; *) page=table ;; esac
    i=0 failed=0
    while [ "$i" -lt "$2" ]; do
        if [ "$i" -eq 0 ]; then "$BIN" navigate "$URL/$page.html?w=$1"
        elif [ $((i % 20)) -eq 10 ]; then "$BIN" tab new "$URL/$page.html?w=$1"
        else case $((i % 5)) in
            0) "$BIN" snapshot ;;
            1) "$BIN" click Mark ;;
            2) "$BIN" text max_bytes=400 ;;
            3) "$BIN" eval location.href ;;
            4) "$BIN" tab list ;;
        esac
        fi >>"$OUT/w$1.all" 2>&1 || failed=$((failed + 1))
        i=$((i + 1))
    done
    "$BIN" tab list >"$OUT/w$1.tabs" 2>&1
    echo "$failed" >"$OUT/w$1.failed"
}
rss_before=$(daemon_mb)
started=$(date +%s)
workers=""
for k in 1 2 3; do
    [ "$k" = 1 ] && share=$((COMMANDS - 2 * (COMMANDS / 3))) || share=$((COMMANDS / 3))
    (worker "$k" "$share") &
    workers="$workers $!"
done
# shellcheck disable=SC2086
wait $workers
elapsed=$(($(date +%s) - started))
# shellcheck disable=SC2046
set -- $(processes "$ADDR")
failed=0 foreign=0 own=""
for k in 1 2 3; do
    failed=$((failed + $(cat "$OUT/w$k.failed")))
    for other in 1 2 3; do
        [ "$other" = "$k" ] || foreign=$((foreign + $(grep -c "w=$other" "$OUT/w$k.all")))
    done
    own="$own $(grep -c "w=$k" "$OUT/w$k.tabs")"
done
echo
echo "### Many commands, three workspaces at once"
echo
echo "| measure | value |"
echo "|---|---:|"
echo "| commands run, failed | $COMMANDS, $failed |"
echo "| wall time, s | $elapsed |"
echo "| daemon processes at the end | $1 |"
echo "| Chrome browser processes at the end | $2 |"
echo "| all Chrome processes at the end (browser, GPU, utilities, a renderer per tab) | $3 |"
echo "| daemon resident memory, MB: after the run's first command, after the three pages above, before these commands, after them | $rss_first, $rss_pages, $rss_before, $(($4 / 1024)) |"
echo "| Chrome resident memory, all its processes summed, MB | $(($5 / 1024)) |"
echo "| own tabs listed by each workspace at the end |$own |"
echo "| lines of any workspace's output naming another workspace's page | $foreign |"

# A stuck tab: each command is the first one on a tab whose main thread has just blocked for good.
echo
echo "### Stuck tab"
echo
echo "| page | command | wall s | exit | what it said |"
echo "|---|---|---:|---:|---|"
said() {
    line=$(grep -o 'status=[a-z]* kind=[a-z-]*' "$1.err" | head -n 1)
    [ -n "$line" ] || line=$(head -n 1 "$1" | grep -v '^<' | cut -c1-70)
    echo "${line:-answered}"
}
n=0
for command in "snapshot" "click Press" "text" "eval document.title" "eval for(;;){}"; do
    n=$((n + 1))
    export BROWSER_CMD_SESSION="stuck-$n"
    if [ "$command" = "eval for(;;){}" ]; then
        "$BIN" navigate "$URL/stuck.html" >/dev/null 2>&1
        page="healthy until the command"
    else
        "$BIN" navigate "$URL/stuck.html?block" >/dev/null 2>&1
        sleep 4
        page="main thread blocked"
    fi
    if [ "$n" -eq 1 ]; then
        # shellcheck disable=SC2086
        timed "$OUT/stuck-$n" "$BIN" $command >"$OUT/stuck-$n.time" &
        stuck=$!
        sleep 2
        export BROWSER_CMD_SESSION=latency
        meanwhile_eval=$(timed "$OUT/meanwhile-eval" "$BIN" eval document.title)
        meanwhile_click=$(timed "$OUT/meanwhile-click" "$BIN" click Mark)
        export BROWSER_CMD_SESSION="stuck-$n"
        wait "$stuck"
        result=$(cat "$OUT/stuck-$n.time")
        after=$(timed "$OUT/after" "$BIN" navigate "$URL/small.html")
    else
        # shellcheck disable=SC2086
        result=$(timed "$OUT/stuck-$n" "$BIN" $command)
    fi
    echo "| $page | \`$command\` | ${result% *} | ${result#* } | $(said "$OUT/stuck-$n") |"
done
export BROWSER_CMD_SESSION=never
result=$(timed "$OUT/never-navigate" "$BIN" navigate "$URL/never.html")
echo "| document never finishes loading | \`navigate\` | ${result% *} | ${result#* } | $(said "$OUT/never-navigate") |"
n=0
for command in "snapshot" "click Press" "text" "eval document.readyState"; do
    n=$((n + 1))
    # shellcheck disable=SC2086
    result=$(timed "$OUT/never-$n" "$BIN" $command)
    echo "| document never finishes loading | \`$command\` | ${result% *} | ${result#* } | $(said "$OUT/never-$n") |"
done
echo "| another session's tab, while the first row waited | \`eval document.title\` | ${meanwhile_eval% *} | ${meanwhile_eval#* } | $(said "$OUT/meanwhile-eval") |"
echo "| another session's tab, while the first row waited | \`click Mark\` | ${meanwhile_click% *} | ${meanwhile_click#* } | $(said "$OUT/meanwhile-click") |"
echo "| the stuck session, right after the first row | \`navigate\` | ${after% *} | ${after#* } | $(said "$OUT/after") |"
echo
echo "The whole answer of the first row, stdout then stderr:"
echo
echo '```'
cat "$OUT/stuck-1" "$OUT/stuck-1.err"
echo '```'

during=$(counts "$ADDR")
"$BIN" stop >/dev/null 2>&1
stopped_in=$(gone_after "$ADDR" 30)
after_stop=$(counts "$ADDR")

# A second daemon, told to stop after $IDLE seconds without a command and to leave out the pauses of a hand.
export BROWSER_CMD_ADDR="$IDLE_ADDR" BROWSER_CMD_STOP_IDLE_SECS="$IDLE" BROWSER_CMD_PACE=0 BROWSER_CMD_SESSION=idle
idle_cold=$(timed "$OUT/idle-cold" "$BIN" navigate "$URL/small.html")
unpaced=$(repeated "$RUNS" "$BIN" click Mark)
idle_up=$(counts "$IDLE_ADDR")
idle_gone=$(gone_after "$IDLE_ADDR" $((IDLE + 60)))
idle_again=$(timed "$OUT/idle-again" "$BIN" navigate "$URL/small.html")
idle_back=$(counts "$IDLE_ADDR")
"$BIN" stop >/dev/null 2>&1
idle_stopped_in=$(gone_after "$IDLE_ADDR" 30)
idle_after=$(counts "$IDLE_ADDR")

echo
echo "### Start, idle stop and what is left behind"
echo
echo "Process counts are: daemons, Chrome browser processes, all Chrome processes of this run."
echo
echo "| measure | value |"
echo "|---|---:|"
echo "| first \`navigate\`, cold (daemon and Chrome start on a new profile), s, exit | $cold |"
echo "| the same \`navigate\` again, warm, s, exit | $warm |"
echo "| processes before the first command | $before |"
echo "| processes after every measurement above | $during |"
echo "| processes after \`stop\`, and seconds until they were gone | $after_stop, $stopped_in |"
echo "| second daemon on the same profile, \`BROWSER_CMD_STOP_IDLE_SECS=$IDLE\`: first \`navigate\`, s, exit | $idle_cold |"
echo "| $RUNS \`click Mark\` on it, started with \`BROWSER_CMD_PACE=0\`: median, p95, max ms, failed | $unpaced |"
echo "| its processes after those commands | $idle_up |"
echo "| seconds after its last answer until no process of it was left (polled each second) | $idle_gone |"
echo "| next \`navigate\` after it stopped itself, s, exit | $idle_again |"
echo "| its processes after that command | $idle_back |"
echo "| its processes after \`stop\`, and seconds until they were gone | $idle_after, $idle_stopped_in |"

[ "$after_stop" = "0 0 0" ] && [ "$idle_after" = "0 0 0" ] || { echo; echo "LEFT BEHIND: processes of this run are still alive"; exit 1; }
