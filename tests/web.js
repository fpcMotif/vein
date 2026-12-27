// Run by `vein eval` and by Node. Both must print the same.
(async () => {
  const out = [], log = (...a) => out.push(JSON.stringify(a));
  const all = async (s) => { const o = []; for await (const x of s) o.push(x); return o; };
  let n = 0;
  log(await all(new ReadableStream({ pull(c) { n < 4 ? c.enqueue(n++) : c.close(); } })));
  log(await all(ReadableStream.from(["ab", "cd"]).pipeThrough(new TransformStream({ transform(x, c) { c.enqueue(x.toUpperCase()); c.enqueue("-"); }, flush(c) { c.enqueue("end"); } }))));
  const [a, b] = ReadableStream.from([1, 2, 3]).tee(); log(await all(a), await all(b));
  const bytes = new TextEncoder().encode("aé€😀z"); const cut = [...bytes].map((x) => Uint8Array.of(x));
  log(await all(ReadableStream.from(cut).pipeThrough(new TextDecoderStream())));
  const got = []; let ended = false; const w = new WritableStream({ async write(x) { await null; got.push(x); }, close() { ended = true; } }); await ReadableStream.from([5, 6]).pipeTo(w); log(got, ended);
  const bad = new ReadableStream({ start(c) { c.error(new Error("no")); } }); await bad.getReader().read().catch((e) => log(e.message));
  const w2 = new WritableStream({ write() { throw new Error("full"); } }); const g = w2.getWriter(); await g.write(1).catch((e) => log(e.message)); await g.closed.catch((e) => log("closed", e.message));
  log(await new Response("hé").text(), await new Response(ReadableStream.from([new TextEncoder().encode("st"), new TextEncoder().encode("ream")])).text());
  const r = new Response("body"), c = r.clone(); log(await all(r.body.pipeThrough(new TextDecoderStream())), await c.text(), r.bodyUsed);
  const small = new Uint8Array(4); log(new TextEncoder().encodeInto("aé€", small), [...small]);
  log(new TextDecoder("utf-16le").decode(Uint8Array.of(104, 0, 105, 0)), new TextDecoder("windows-1252").decode(Uint8Array.of(0x80)));
  try { new TextDecoder("utf-8", { fatal: true }).decode(Uint8Array.of(255)); } catch (e) { log(e instanceof TypeError); }
  const u = new URL("../x?a=1&b=2#h", "https://u:p@e.com:8080/a/b/c"); u.searchParams.append("c d", "é&"); log(u.href, u.origin, u.host, [...u.searchParams]);
  u.searchParams.delete("a"); u.hash = ""; u.port = "443"; log(u.href);
  log(structuredClone({ a: [1, new Date(5)], m: new Map([[1, { x: 1 }]]).size }), btoa("hi\xff"), atob("aGk="));
  const ac = new AbortController(); let hit = 0; ac.signal.addEventListener("abort", () => hit++); ac.abort(); ac.abort(); log(hit, ac.signal.aborted, ac.signal.reason.name);
  const order = []; setTimeout(() => order.push("t2"), 2); setTimeout(() => order.push("t0"), 0); queueMicrotask(() => order.push("m")); Promise.resolve().then(() => order.push("p")); order.push("s"); await new Promise((ok) => setTimeout(ok, 10)); log(order);
  const h = new Headers({ "X-A": "1" }); h.append("x-a", "2"); log(h.get("X-a"), [...h]);
  const f = new FormData(); f.append("a", "1"); f.append("a", "2"); log(f.getAll("a"), f.has("b"));
  log(await new Blob(["ab", Uint8Array.of(99)], { type: "text/plain" }).slice(1).text());
  const et = new EventTarget(); let e1 = 0; et.addEventListener("x", (e) => { e1 += e.detail; }, { once: true }); et.dispatchEvent(new CustomEvent("x", { detail: 3 })); et.dispatchEvent(new CustomEvent("x", { detail: 3 })); log(e1);
  for (const fmt of ["gzip", "deflate", "deflate-raw"]) { const gz = await new Response(ReadableStream.from([new TextEncoder().encode("zip:" + fmt)]).pipeThrough(new CompressionStream(fmt))).arrayBuffer(); log(fmt, await new Response(ReadableStream.from([new Uint8Array(gz)]).pipeThrough(new DecompressionStream(fmt))).text()); }
  console.log(out.join("\n"));
})().catch((e) => console.log("FAILED", e.stack));
