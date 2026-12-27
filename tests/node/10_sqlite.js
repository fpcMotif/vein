'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');

let checks = 0;
function check(name, val) {
  checks++;
  console.log(`[10_sqlite] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`);
}

// 1. In-memory DatabaseSync (:memory:): exec, prepare, run, get, all, positional ? and named parameters
const memDb = new DatabaseSync(':memory:');
memDb.exec(`
  CREATE TABLE items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    weight REAL,
    payload BLOB,
    note TEXT
  );
`);

const insertPos = memDb.prepare(
  'INSERT INTO items (name, weight, payload, note) VALUES (?, ?, ?, ?)'
);
const r1 = insertPos.run('alpha', 1.25, Buffer.from([0xde, 0xad, 0x00, 0xff]), null);
assert.equal(Number(r1.changes), 1);
assert.equal(Number(r1.lastInsertRowid), 1);

const insertNamed = memDb.prepare(
  'INSERT INTO items (name, weight, payload, note) VALUES (:name, :weight, :payload, :note)'
);
const r2 = insertNamed.run({
  name: 'beta-🚀',
  weight: -42.5,
  payload: new Uint8Array([1, 2, 3]),
  note: 'has unicode',
});
assert.equal(Number(r2.changes), 1);
assert.equal(Number(r2.lastInsertRowid), 2);

// Verify NULL, INTEGER, REAL, TEXT, BLOB types
const getById = memDb.prepare('SELECT id, name, weight, payload, note FROM items WHERE id = ?');
const row1 = getById.get(1);
assert.equal(row1.id, 1);
assert.equal(row1.name, 'alpha');
assert.equal(row1.weight, 1.25);
assert.equal(row1.note, null);
assert.equal(row1.payload instanceof Uint8Array, true);
assert.deepStrictEqual([...row1.payload], [0xde, 0xad, 0x00, 0xff]);

const missingRow = getById.get(999);
assert.equal(missingRow, undefined);

const getByNamed = memDb.prepare('SELECT id, name, weight, note FROM items WHERE name = :name');
const row2 = getByNamed.get({ name: 'beta-🚀' });
assert.deepStrictEqual(
  { id: row2.id, name: row2.name, weight: row2.weight, note: row2.note },
  { id: 2, name: 'beta-🚀', weight: -42.5, note: 'has unicode' }
);

const allRows = memDb
  .prepare('SELECT id, name, weight, note FROM items ORDER BY id ASC')
  .all()
  .map((r) => ({ id: r.id, name: r.name, weight: r.weight, note: r.note }));
assert.equal(allRows.length, 2);
check('memory_crud_and_types', { allRows, blobBytes: [...row1.payload] });

// 2. Transactions (COMMIT & ROLLBACK)
memDb.exec('BEGIN');
insertPos.run('committed_item', 9.0, null, 'ok');
memDb.exec('COMMIT');

memDb.exec('BEGIN');
insertPos.run('rolled_back_item', 0.0, null, 'gone');
assert.equal(
  memDb.prepare('SELECT COUNT(*) AS c FROM items').get().c,
  4
);
memDb.exec('ROLLBACK');

const postRollbackNames = memDb
  .prepare('SELECT name FROM items ORDER BY id ASC')
  .all()
  .map((r) => r.name);
assert.deepStrictEqual(postRollbackNames, ['alpha', 'beta-🚀', 'committed_item']);
memDb.close();
check('transactions', postRollbackNames);

// 3. File-backed SQLite persistence across close() and reopen
const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'vein-sqlite-'));
const dbFile = path.join(tmpDir, 'persistent.sqlite');
try {
  const db1 = new DatabaseSync(dbFile);
  db1.exec('CREATE TABLE kv (k TEXT PRIMARY KEY, v INTEGER NOT NULL)');
  const put = db1.prepare('INSERT INTO kv (k, v) VALUES (?, ?)');
  put.run('engines', 1);
  put.run('speed', 100);
  db1.close();

  const db2 = new DatabaseSync(dbFile);
  const persisted = db2
    .prepare('SELECT k, v FROM kv ORDER BY k ASC')
    .all()
    .map((r) => ({ k: r.k, v: r.v }));
  assert.deepStrictEqual(persisted, [
    { k: 'engines', v: 1 },
    { k: 'speed', v: 100 },
  ]);
  db2.close();
  check('file_persistence', persisted);
} finally {
  fs.rmSync(tmpDir, { recursive: true, force: true });
}

console.log(`[10_sqlite] PASS (${checks} checks)`);
