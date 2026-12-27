// ~1MB JSON parse + stringify round-trip benchmark
const items = [];
for (let i = 0; i < 4000; i++) {
  items.push({
    id: i,
    name: "item_" + i,
    active: (i & 1) === 0,
    score: (i * 17.25) % 1000,
    tags: ["alpha", "beta_" + (i % 10), "gamma"],
    meta: { region: "us-east-1", rev: i % 50, note: "payload-text-" + (i * 3) },
  });
}
const payload = JSON.stringify({ version: 1, count: items.length, items });

let checksum = 0;
for (let iter = 0; iter < 5; iter++) {
  const parsed = JSON.parse(payload);
  const re = JSON.stringify(parsed);
  checksum += parsed.items.length + re.length;
}
console.log("RESULT:" + checksum);
