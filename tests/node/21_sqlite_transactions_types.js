'use strict';
const assert = require('node:assert/strict');
const { DatabaseSync } = require('node:sqlite');

let checks = 0;
function check(name, val) {
  checks++;
  console.log(
    `[21_sqlite_transactions_types] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`
  );
}

const db = new DatabaseSync(':memory:');
db.exec(`
  CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    email TEXT NOT NULL UNIQUE,
    bio TEXT
  );
  CREATE TABLE orders (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL,
    cents INTEGER NOT NULL,
    ratio REAL NOT NULL,
    raw BLOB,
    FOREIGN KEY(user_id) REFERENCES users(id)
  );
`);

// 1. Boundary types: safe integers, 0, negative, empty string vs NULL, SQL injection literal, binary BLOBs
const insUser = db.prepare('INSERT INTO users (id, email, bio) VALUES (?, ?, ?)');
insUser.run(1, 'alice@example.com', '');
insUser.run(2, 'bob@example.com', null);
insUser.run(3, "mallory'; DROP TABLE users; --@example.com", 'unicode: café 🚀 𝄞');

// UNIQUE constraint violation must throw and leave existing rows intact
assert.throws(() => insUser.run(4, 'alice@example.com', 'dup'));
assert.equal(db.prepare('SELECT COUNT(*) AS n FROM users').get().n, 3);

const insOrder = db.prepare(
  'INSERT INTO orders (user_id, cents, ratio, raw) VALUES (?, ?, ?, ?)'
);
insOrder.run(1, 0, 0.0, new Uint8Array(0));
insOrder.run(1, 9007199254740991, 3.141592653589793, Buffer.from([0x00, 0xff, 0xfe, 0x00, 0x42]));
insOrder.run(2, -5000, -0.125, null);

const edgeOrder = db
  .prepare('SELECT cents, ratio, raw FROM orders WHERE user_id = 1 ORDER BY id ASC')
  .all();
assert.equal(edgeOrder[0].cents, 0);
assert.equal(edgeOrder[0].ratio, 0);
assert.equal(edgeOrder[0].raw.length, 0);
assert.equal(edgeOrder[1].cents, 9007199254740991);
assert.equal(edgeOrder[1].ratio, 3.141592653589793);
assert.deepStrictEqual([...edgeOrder[1].raw], [0x00, 0xff, 0xfe, 0x00, 0x42]);

const mallory = db.prepare('SELECT email, bio FROM users WHERE id = 3').get();
assert.equal(mallory.bio, 'unicode: café 🚀 𝄞');
const alice = db.prepare('SELECT bio FROM users WHERE id = 1').get();
const bob = db.prepare('SELECT bio FROM users WHERE id = 2').get();
assert.equal(alice.bio, '');
assert.equal(bob.bio, null);

check('boundary_types_and_unique', {
  usersCount: 3,
  maxSafeInt: edgeOrder[1].cents,
  emptyVsNull: [alice.bio, bob.bio],
});

// 2. SAVEPOINT / ROLLBACK TO / RELEASE nested transaction control
db.exec('BEGIN');
insOrder.run(2, 1000, 1.0, null);
db.exec('SAVEPOINT sp_inner');
insOrder.run(2, 999999, 9.9, null);
db.exec('ROLLBACK TO sp_inner');
db.exec('RELEASE sp_inner');
insOrder.run(2, 2500, 2.5, null);
db.exec('COMMIT');

const bobOrders = db
  .prepare('SELECT cents FROM orders WHERE user_id = 2 ORDER BY id ASC')
  .all()
  .map((r) => r.cents);
assert.deepStrictEqual(bobOrders, [-5000, 1000, 2500]);
check('savepoint_rollback', bobOrders);

// 3. Prepared statement reuse across 50 inserts + relational JOIN & GROUP BY aggregation
db.exec('BEGIN');
for (let i = 1; i <= 50; i++) {
  insOrder.run(3, i * 10, i / 10, null);
}
db.exec('COMMIT');

const summary = db
  .prepare(`
    SELECT u.id AS uid, COUNT(o.id) AS cnt, SUM(o.cents) AS total_cents
    FROM users u
    JOIN orders o ON o.user_id = u.id
    WHERE u.id IN (2, 3)
    GROUP BY u.id
    ORDER BY u.id ASC
  `)
  .all()
  .map((r) => ({ uid: r.uid, cnt: r.cnt, total_cents: r.total_cents }));

// Sum(1..50) * 10 = 1275 * 10 = 12750
assert.deepStrictEqual(summary, [
  { uid: 2, cnt: 3, total_cents: -1500 },
  { uid: 3, cnt: 50, total_cents: 12750 },
]);
check('join_group_by_summary', summary);

db.close();
console.log(`[21_sqlite_transactions_types] PASS (${checks} checks)`);
