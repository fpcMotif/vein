#!/bin/bash
# Checks the engine. Give it the program to test, or it uses the release build.
cd "$(dirname "$0")" || exit 1
case "$1" in ""|/*) ;; *) set -- "$OLDPWD/$1";; esac
V=${1:-../target/release/vein}; ok=0
dir=$(mktemp -d); python3 server.py > "$dir/port" & server=$!; trap 'kill $server; rm -rf "$dir"' EXIT
for _ in $(seq 50); do [ -s "$dir/port" ] && break; sleep 0.1; done; at="http://127.0.0.1:$(cat "$dir/port")"
is() { [ "$2" = "$3" ] && echo "$1: ok" || { echo "$1: $2"; ok=1; }; }
is page "$("$V" html "$at/page.html" 2>&1 >/dev/null)" "all ok"
is "sockets, cookies and storage" "$("$V" eval "$at/net.html" result --profile "$dir/home" 2>&1)" "ok 1"
is "storage kept for the next time" "$("$V" eval "$at/net.html" result --profile "$dir/home" 2>&1)" "ok 2"
is "workers, ports, clones" "$("$V" eval "$at/workers.html" "run()" 2>/dev/null)" "ok"
is "video and audio" "$("$V" eval "$at/media.html" "run()" --wait 25000 2>&1)" "ok"
is "element.animate" "$("$V" eval "$at/animate.html" result 2>&1)" "ok"
is "node runtime (zlib, crypto, sqlite)" "$("$V" run -e 'const z=require("node:zlib"),c=require("node:crypto"),{DatabaseSync}=require("node:sqlite"),d=new DatabaseSync(":memory:");d.exec("CREATE TABLE t(x INT);INSERT INTO t VALUES(42)");const u=z.gunzipSync(z.gzipSync(Buffer.from("vein"))).toString();console.log(u,c.createHash("sha256").update(u).digest("hex").slice(0,8),d.prepare("SELECT x FROM t").get().x)' 2>&1)" "vein 099d67bf 42"
if command -v node >/dev/null; then
  diff <("$V" eval "data:text/html,<p>" "$(cat web.js)" 2>&1 >/dev/null) <(node web.js) && echo "web classes (page): same as Node" || ok=1
  diff <("$V" run web.js 2>&1) <(node web.js) && echo "web classes (vein run): same as Node" || ok=1
fi
exit $ok
