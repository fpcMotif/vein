/* Self-contained Web Platform Tests (WPT) testharness.js for Vein.
 * Implements WPT subtest lifecycle, synchronous/async/promise tests, assertions,
 * worker test aggregation (fetch_tests_from_worker), and completion callbacks.
 */
(function (G) {
  "use strict";

  if (!G.GLOBAL) {
    const isWindow = () => typeof G.window !== "undefined" && typeof G.document !== "undefined";
    const isWorker = () =>
      !isWindow() &&
      (typeof G.WorkerGlobalScope !== "undefined" ||
        typeof G.DedicatedWorkerGlobalScope !== "undefined" ||
        typeof G.importScripts === "function");
    G.GLOBAL = {
      isWindow,
      isWorker,
      isShadowRealm: () => !isWindow() && !isWorker(),
    };
  }

  const STATUS = {
    PASS: 0,
    FAIL: 1,
    TIMEOUT: 2,
    NOTRUN: 3,
    PRECONDITION_FAILED: 4,
  };

  const HARNESS_STATUS = {
    OK: 0,
    ERROR: 1,
    TIMEOUT: 2,
    PRECONDITION_FAILED: 3,
  };

  const DOM_EXCEPTION_NAMES_BY_CODE = {
    1: "IndexSizeError",
    3: "HierarchyRequestError",
    4: "WrongDocumentError",
    5: "InvalidCharacterError",
    7: "NoModificationAllowedError",
    8: "NotFoundError",
    9: "NotSupportedError",
    10: "InUseAttributeError",
    11: "InvalidStateError",
    12: "SyntaxError",
    13: "InvalidModificationError",
    14: "NamespaceError",
    15: "InvalidAccessError",
    17: "TypeMismatchError",
    18: "SecurityError",
    19: "NetworkError",
    20: "AbortError",
    21: "URLMismatchError",
    22: "QuotaExceededError",
    23: "TimeoutError",
    24: "InvalidNodeTypeError",
    25: "DataCloneError",
  };

  const LEGACY_DOM_CODE_ALIASES = {
    INDEX_SIZE_ERR: "IndexSizeError",
    HIERARCHY_REQUEST_ERR: "HierarchyRequestError",
    WRONG_DOCUMENT_ERR: "WrongDocumentError",
    INVALID_CHARACTER_ERR: "InvalidCharacterError",
    NO_MODIFICATION_ALLOWED_ERR: "NoModificationAllowedError",
    NOT_FOUND_ERR: "NotFoundError",
    NOT_SUPPORTED_ERR: "NotSupportedError",
    INUSE_ATTRIBUTE_ERR: "InUseAttributeError",
    INVALID_STATE_ERR: "InvalidStateError",
    SYNTAX_ERR: "SyntaxError",
    INVALID_MODIFICATION_ERR: "InvalidModificationError",
    NAMESPACE_ERR: "NamespaceError",
    INVALID_ACCESS_ERR: "InvalidAccessError",
    TYPE_MISMATCH_ERR: "TypeMismatchError",
    SECURITY_ERR: "SecurityError",
    NETWORK_ERR: "NetworkError",
    ABORT_ERR: "AbortError",
    URL_MISMATCH_ERR: "URLMismatchError",
    QUOTA_EXCEEDED_ERR: "QuotaExceededError",
    TIMEOUT_ERR: "TimeoutError",
    INVALID_NODE_TYPE_ERR: "InvalidNodeTypeError",
    DATA_CLONE_ERR: "DataCloneError",
  };

  class AssertionError extends Error {
    constructor(message) {
      super(message);
      this.name = "AssertionError";
    }
  }

  class OptionalFeatureUnsupportedError extends AssertionError {
    constructor(message) {
      super(message);
      this.name = "OptionalFeatureUnsupportedError";
    }
  }

  function sameValue(a, b) {
    if (a === b) {
      return a !== 0 || 1 / a === 1 / b;
    }
    return a !== a && b !== b;
  }

  function format_value(val, seen) {
    if (!seen) seen = [];
    if (val === null) return "null";
    if (val === undefined) return "undefined";
    const t = typeof val;
    if (t === "boolean") return String(val);
    if (t === "number") {
      if (Object.is(val, -0)) return "-0";
      return String(val);
    }
    if (t === "bigint") return val.toString() + "n";
    if (t === "symbol") return String(val);
    if (t === "string") return JSON.stringify(val);
    if (t === "function") return `function "${val.name || ""}"`;
    if (seen.includes(val)) return "[Circular]";
    const nextSeen = [...seen, val];
    if (Array.isArray(val)) {
      return "[" + val.slice(0, 32).map((x) => format_value(x, nextSeen)).join(", ") + (val.length > 32 ? ", ..." : "") + "]";
    }
    if (ArrayBuffer.isView(val) && !(val instanceof DataView)) {
      const arr = Array.from(val.slice(0, 32));
      return `${val.constructor.name}([${arr.map((x) => format_value(x, nextSeen)).join(", ")}${val.length > 32 ? ", ..." : ""}])`;
    }
    if (val instanceof Error) {
      return `${val.name}: ${val.message}`;
    }
    if (typeof val.nodeType === "number" && typeof val.nodeName === "string") {
      return `<${val.nodeName.toLowerCase()}>`;
    }
    try {
      return Object.prototype.toString.call(val);
    } catch (_) {
      return "[object]";
    }
  }

  function formatErr(e) {
    if (e === null || e === undefined) return String(e);
    if (typeof e === "object") {
      if (typeof e.message === "string" && e.message.length > 0) {
        return e.name && e.name !== "AssertionError" ? `${e.name}: ${e.message}` : e.message;
      }
      if (e.name) return String(e.name);
    }
    return String(e);
  }

  const settings = {
    output: true,
    explicit_done: false,
    explicit_timeout: false,
    allow_uncaught_exception: false,
    timeout_multiplier: 1,
    single_test: false,
  };

  const tests = [];
  const startCallbacks = [];
  const testStateCallbacks = [];
  const resultCallbacks = [];
  const completionCallbacks = [];

  let started = false;
  let allLoaded = false;
  let completed = false;
  let pendingAsyncCount = 0;
  let pendingPromiseCount = 0;
  let pendingWorkerCount = 0;
  let promiseChain = Promise.resolve();
  const harnessStatus = {
    status: HARNESS_STATUS.OK,
    message: null,
    stack: null,
  };

  function ensureStarted() {
    if (started) return;
    started = true;
    for (const cb of startCallbacks) {
      try {
        cb({});
      } catch (_) {}
    }
  }

  function renderHtmlOutput() {
    if (!settings.output || !G.GLOBAL.isWindow() || !G.document) return;
    const logEl = G.document.getElementById("log");
    if (!logEl) return;
    const passCount = tests.filter((t) => t.status === STATUS.PASS).length;
    logEl.textContent = `${passCount}/${tests.length} passed`;
  }

  function checkComplete() {
    if (completed) return;
    if (!allLoaded) return;
    if (pendingAsyncCount > 0 || pendingPromiseCount > 0 || pendingWorkerCount > 0) return;

    // Defer one microtask so chained callbacks settle cleanly before completion fires
    Promise.resolve().then(() => {
      if (completed || !allLoaded) return;
      if (pendingAsyncCount > 0 || pendingPromiseCount > 0 || pendingWorkerCount > 0) return;
      completed = true;
      renderHtmlOutput();
      const snapshot = tests.slice();
      for (const cb of completionCallbacks) {
        try {
          cb(snapshot, harnessStatus);
        } catch (_) {}
      }
      if (G.GLOBAL.isWorker() && typeof G.postMessage === "function") {
        try {
          G.postMessage({
            __wpt_testharness__: true,
            type: "complete",
            tests: snapshot.map((t) => ({
              name: t.name,
              status: t.status,
              message: t.message,
              stack: t.stack,
            })),
            status: {
              status: harnessStatus.status,
              message: harnessStatus.message,
              stack: harnessStatus.stack,
            },
          });
        } catch (_) {}
      }
    });
  }

  class Test {
    constructor(name, properties) {
      ensureStarted();
      this.name = name !== undefined && name !== null ? String(name) : `Untitled test ${tests.length + 1}`;
      this.properties = properties || {};
      this.phase = 0; // 0=INITIAL, 1=STARTED, 2=HAS_RESULT, 3=CLEANING, 4=COMPLETE
      this.status = STATUS.NOTRUN;
      this.message = null;
      this.stack = null;
      this._cleanups = [];
      this._isAsync = false;
      tests.push(this);
    }

    add_cleanup(fn) {
      if (typeof fn === "function") {
        this._cleanups.push(fn);
      }
    }

    _notifyState() {
      for (const cb of testStateCallbacks) {
        try {
          cb(this);
        } catch (_) {}
      }
    }

    _runCleanupsSync() {
      const fns = this._cleanups.splice(0);
      for (const fn of fns) {
        try {
          fn();
        } catch (err) {
          if (this.status === STATUS.PASS) {
            this.status = STATUS.FAIL;
            this.message = `Cleanup failed: ${formatErr(err)}`;
            this.stack = err && err.stack ? String(err.stack) : null;
          }
        }
      }
    }

    async _runCleanupsAsync() {
      const fns = this._cleanups.splice(0);
      for (const fn of fns) {
        try {
          await fn();
        } catch (err) {
          if (this.status === STATUS.PASS) {
            this.status = STATUS.FAIL;
            this.message = `Cleanup failed: ${formatErr(err)}`;
            this.stack = err && err.stack ? String(err.stack) : null;
          }
        }
      }
    }

    _finalize() {
      this.phase = 4;
      for (const cb of resultCallbacks) {
        try {
          cb(this);
        } catch (_) {}
      }
      if (this._isAsync) {
        this._isAsync = false;
        pendingAsyncCount = Math.max(0, pendingAsyncCount - 1);
      }
      checkComplete();
    }

    set_status(status, message, stack) {
      if (this.phase >= 2) return;
      this.phase = 2;
      this.status = status;
      this.message = message ?? null;
      this.stack = stack ?? null;
    }

    step(fn, thisObj, ...args) {
      if (this.phase >= 2) return undefined;
      if (this.phase === 0) {
        this.phase = 1;
        this._notifyState();
      }
      try {
        return fn.apply(thisObj || this, args);
      } catch (err) {
        const st =
          err instanceof OptionalFeatureUnsupportedError
            ? STATUS.PRECONDITION_FAILED
            : STATUS.FAIL;
        this.set_status(st, formatErr(err), err && err.stack ? String(err.stack) : null);
        this._runCleanupsSync();
        this._finalize();
        return undefined;
      }
    }

    step_func(fn, thisObj) {
      const self = this;
      return function (...args) {
        return self.step(fn, thisObj || this, ...args);
      };
    }

    step_func_done(fn, thisObj) {
      const self = this;
      return function (...args) {
        if (fn) {
          self.step(fn, thisObj || this, ...args);
        }
        self.done();
      };
    }

    unreached_func(description) {
      return this.step_func(() => {
        assert_unreached(description);
      });
    }

    step_timeout(fn, timeoutMs, ...args) {
      const mult = settings.timeout_multiplier || 1;
      return setTimeout(
        this.step_func(() => fn.apply(this, args)),
        (timeoutMs || 0) * mult
      );
    }

    force_timeout() {
      if (this.phase >= 2) return;
      this.set_status(STATUS.TIMEOUT, "Test timed out", null);
      this._runCleanupsSync();
      this._finalize();
    }

    done() {
      if (this.phase >= 2) return;
      this.set_status(STATUS.PASS, null, null);
      this._runCleanupsSync();
      this._finalize();
    }
  }

  Test.statuses = STATUS;
  Test.prototype.PASS = STATUS.PASS;
  Test.prototype.FAIL = STATUS.FAIL;
  Test.prototype.TIMEOUT = STATUS.TIMEOUT;
  Test.prototype.NOTRUN = STATUS.NOTRUN;
  Test.prototype.PRECONDITION_FAILED = STATUS.PRECONDITION_FAILED;

  function setup(funcOrProps, maybeProps) {
    let fn = null;
    let props = null;
    if (typeof funcOrProps === "function") {
      fn = funcOrProps;
      props = maybeProps || {};
    } else {
      props = funcOrProps || {};
    }
    for (const k of Object.keys(props)) {
      if (k in settings) settings[k] = props[k];
    }
    if (fn) {
      try {
        fn();
      } catch (err) {
        harnessStatus.status = HARNESS_STATUS.ERROR;
        harnessStatus.message = formatErr(err);
        harnessStatus.stack = err && err.stack ? String(err.stack) : null;
      }
    }
  }

  function test(func, name, properties) {
    const t = new Test(name, properties);
    t.step(func, t, t);
    if (t.phase < 2) {
      t.done();
    }
  }

  function async_test(funcOrName, nameOrProps, maybeProps) {
    let fn = null;
    let name = null;
    let props = null;
    if (typeof funcOrName === "function") {
      fn = funcOrName;
      name = nameOrProps;
      props = maybeProps;
    } else {
      name = funcOrName;
      props = nameOrProps;
    }
    const t = new Test(name, props);
    t._isAsync = true;
    pendingAsyncCount++;
    if (fn) {
      t.step(fn, t, t);
    }
    return t;
  }

  function promise_test(func, name, properties) {
    if (typeof func !== "function") {
      const bad = new Test(name, properties);
      bad.set_status(STATUS.FAIL, "promise_test requires a function", null);
      bad._finalize();
      return;
    }
    const t = new Test(name, properties);
    pendingPromiseCount++;
    promiseChain = promiseChain.then(async () => {
      t.phase = 1;
      t._notifyState();
      try {
        const res = func(t);
        if (!res || typeof res.then !== "function") {
          // Official WPT allows async functions or functions returning a Thenable; if undefined, still pass if synchronous or fail?
          // In WPT testharness.js, promise_test wraps with Promise.resolve(func(t)) when async, or checks promise.
          await Promise.resolve(res);
        } else {
          await res;
        }
        if (t.phase < 2) {
          t.set_status(STATUS.PASS, null, null);
        }
      } catch (err) {
        const st =
          err instanceof OptionalFeatureUnsupportedError
            ? STATUS.PRECONDITION_FAILED
            : STATUS.FAIL;
        t.set_status(st, formatErr(err), err && err.stack ? String(err.stack) : null);
      }
      await t._runCleanupsAsync();
      pendingPromiseCount = Math.max(0, pendingPromiseCount - 1);
      t._finalize();
    });
  }

  function done() {
    allLoaded = true;
    checkComplete();
  }

  function fetch_tests_from_worker(workerOrPort) {
    ensureStarted();
    let target = workerOrPort;
    if (workerOrPort && workerOrPort.port && typeof workerOrPort.port.addEventListener === "function") {
      target = workerOrPort.port;
    }
    if (!target || typeof target.addEventListener !== "function") {
      const errTest = new Test("fetch_tests_from_worker");
      errTest.set_status(STATUS.FAIL, "Invalid worker or port passed to fetch_tests_from_worker", null);
      errTest._finalize();
      return Promise.resolve();
    }

    pendingWorkerCount++;
    let settled = false;

    return new Promise((resolve) => {
      const finishWorker = () => {
        if (settled) return;
        settled = true;
        pendingWorkerCount = Math.max(0, pendingWorkerCount - 1);
        resolve();
        checkComplete();
      };

      target.addEventListener("message", (ev) => {
        const data = ev && ev.data;
        if (!data || typeof data !== "object" || data.__wpt_testharness__ !== true) {
          return;
        }
        if (data.type === "complete") {
          if (Array.isArray(data.tests)) {
            for (const wt of data.tests) {
              const mirrored = new Test(wt.name);
              mirrored.set_status(wt.status, wt.message, wt.stack);
              mirrored.phase = 4;
              for (const cb of resultCallbacks) {
                try {
                  cb(mirrored);
                } catch (_) {}
              }
            }
          }
          if (data.status && data.status.status !== HARNESS_STATUS.OK && harnessStatus.status === HARNESS_STATUS.OK) {
            harnessStatus.status = data.status.status;
            harnessStatus.message = data.status.message;
            harnessStatus.stack = data.status.stack;
          }
          finishWorker();
        }
      });

      target.addEventListener("error", (ev) => {
        const msg = (ev && ev.message) || "Worker error during fetch_tests_from_worker";
        if (harnessStatus.status === HARNESS_STATUS.OK) {
          harnessStatus.status = HARNESS_STATUS.ERROR;
          harnessStatus.message = msg;
        }
        finishWorker();
      });

      if (typeof target.start === "function") {
        target.start();
      }
    });
  }

  function step_timeout(fn, timeoutMs, ...args) {
    const mult = settings.timeout_multiplier || 1;
    return setTimeout(() => fn(...args), (timeoutMs || 0) * mult);
  }

  function add_start_callback(cb) {
    if (typeof cb === "function") startCallbacks.push(cb);
  }
  function add_test_state_callback(cb) {
    if (typeof cb === "function") testStateCallbacks.push(cb);
  }
  function add_result_callback(cb) {
    if (typeof cb === "function") resultCallbacks.push(cb);
  }
  function add_completion_callback(cb) {
    if (typeof cb === "function") {
      completionCallbacks.push(cb);
      if (completed) {
        try {
          cb(tests.slice(), harnessStatus);
        } catch (_) {}
      }
    }
  }

  // ---- Assertions ----
  function fail(description, detail) {
    throw new AssertionError(description ? `${detail}: ${description}` : detail);
  }

  function assert_true(actual, description) {
    if (actual !== true) {
      fail(description, `assert_true: expected true got ${format_value(actual)}`);
    }
  }

  function assert_false(actual, description) {
    if (actual !== false) {
      fail(description, `assert_false: expected false got ${format_value(actual)}`);
    }
  }

  function assert_equals(actual, expected, description) {
    if (typeof actual !== typeof expected) {
      fail(
        description,
        `assert_equals: expected (${typeof expected}) ${format_value(expected)} but got (${typeof actual}) ${format_value(actual)}`
      );
    }
    if (!sameValue(actual, expected)) {
      fail(description, `assert_equals: expected ${format_value(expected)} but got ${format_value(actual)}`);
    }
  }

  function assert_not_equals(actual, expected, description) {
    if (sameValue(actual, expected)) {
      fail(description, `assert_not_equals: got disallowed value ${format_value(actual)}`);
    }
  }

  function assert_in_array(actual, expected, description) {
    if (!Array.isArray(expected) || !expected.some((item) => sameValue(actual, item))) {
      fail(description, `assert_in_array: value ${format_value(actual)} not in array ${format_value(expected)}`);
    }
  }

  function assert_array_equals(actual, expected, description) {
    if (actual === null || actual === undefined || typeof actual.length !== "number") {
      fail(description, `assert_array_equals: value is ${format_value(actual)}, expected array-like`);
    }
    if (actual.length !== expected.length) {
      fail(
        description,
        `assert_array_equals: lengths differ, expected array ${format_value(expected)} length ${expected.length}, got ${format_value(actual)} length ${actual.length}`
      );
    }
    for (let i = 0; i < expected.length; i++) {
      if (i in actual !== i in expected) {
        fail(description, `assert_array_equals: property ${i} presence mismatch`);
      }
      if (!sameValue(actual[i], expected[i])) {
        fail(
          description,
          `assert_array_equals: expected property ${i} to be ${format_value(expected[i])} but got ${format_value(actual[i])}`
        );
      }
    }
  }

  function assert_array_approx_equals(actual, expected, epsilon, description) {
    assert_equals(actual.length, expected.length, description);
    for (let i = 0; i < expected.length; i++) {
      assert_approx_equals(actual[i], expected[i], epsilon, description);
    }
  }

  function assert_approx_equals(actual, expected, epsilon, description) {
    if (typeof actual !== "number" || Number.isNaN(actual) || Math.abs(actual - expected) > epsilon) {
      fail(
        description,
        `assert_approx_equals: expected ${format_value(expected)} +/- ${epsilon} but got ${format_value(actual)}`
      );
    }
  }

  function assert_less_than(actual, expected, description) {
    if (!(actual < expected)) {
      fail(description, `assert_less_than: expected a number less than ${format_value(expected)} but got ${format_value(actual)}`);
    }
  }

  function assert_greater_than(actual, expected, description) {
    if (!(actual > expected)) {
      fail(description, `assert_greater_than: expected a number greater than ${format_value(expected)} but got ${format_value(actual)}`);
    }
  }

  function assert_less_than_equal(actual, expected, description) {
    if (!(actual <= expected)) {
      fail(description, `assert_less_than_equal: expected <= ${format_value(expected)} but got ${format_value(actual)}`);
    }
  }

  function assert_greater_than_equal(actual, expected, description) {
    if (!(actual >= expected)) {
      fail(description, `assert_greater_than_equal: expected >= ${format_value(expected)} but got ${format_value(actual)}`);
    }
  }

  function assert_regexp_match(actual, expected, description) {
    if (!expected.test(actual)) {
      fail(description, `assert_regexp_match: expected ${expected} to match ${format_value(actual)}`);
    }
  }

  function assert_class_string(object, classString, description) {
    const actual = Object.prototype.toString.call(object);
    const expected = `[object ${classString}]`;
    assert_equals(actual, expected, description);
  }

  function assert_own_property(object, propertyName, description) {
    if (!Object.prototype.hasOwnProperty.call(object, propertyName)) {
      fail(description, `assert_own_property: expected own property ${JSON.stringify(String(propertyName))} missing`);
    }
  }

  function assert_inherits(object, propertyName, description) {
    if (typeof object !== "object" && typeof object !== "function" || object === null) {
      fail(description, `assert_inherits: provided value is not an object`);
    }
    if (Object.prototype.hasOwnProperty.call(object, propertyName)) {
      fail(description, `assert_inherits: property ${JSON.stringify(String(propertyName))} found directly on object`);
    }
    if (!(propertyName in object)) {
      fail(description, `assert_inherits: property ${JSON.stringify(String(propertyName))} not found in prototype chain`);
    }
  }

  function assert_readonly(object, propertyName, description) {
    const initial = object[propertyName];
    try {
      object[propertyName] = `${String(initial)}_mutated`;
    } catch (_) {}
    assert_equals(object[propertyName], initial, description);
  }

  function assert_throws_js(constructor, func, description) {
    if (typeof constructor !== "function") {
      fail(description, "assert_throws_js: constructor must be a function");
    }
    if (typeof func !== "function") {
      fail(description, "assert_throws_js: target must be a function");
    }
    let threw = false;
    let err = null;
    try {
      func();
    } catch (e) {
      threw = true;
      err = e;
    }
    if (!threw) {
      fail(description, `assert_throws_js: function "${func}" did not throw`);
    }
    if (err === null || typeof err !== "object") {
      fail(description, `assert_throws_js: threw primitive ${format_value(err)} instead of ${constructor.name}`);
    }
    if (!(err instanceof constructor) && err.constructor !== constructor) {
      fail(
        description,
        `assert_throws_js: function threw ${format_value(err)} (${err.name || typeof err}), expected ${constructor.name}`
      );
    }
  }

  function checkDomException(err, type, domCtor, description, fnName) {
    if (err === null || typeof err !== "object") {
      fail(description, `${fnName}: threw primitive ${format_value(err)} instead of DOMException`);
    }
    let expectedName = type;
    if (typeof type === "number") {
      expectedName = DOM_EXCEPTION_NAMES_BY_CODE[type] || String(type);
    } else if (typeof type === "string" && LEGACY_DOM_CODE_ALIASES[type]) {
      expectedName = LEGACY_DOM_CODE_ALIASES[type];
    }
    const ctor = domCtor || G.DOMException;
    if (ctor && !(err instanceof ctor) && err.constructor && err.constructor.name !== "DOMException") {
      fail(description, `${fnName}: threw ${format_value(err)} which is not a DOMException`);
    }
    if (err.name !== expectedName) {
      fail(description, `${fnName}: threw DOMException with name "${err.name}", expected "${expectedName}"`);
    }
  }

  function assert_throws_dom(type, funcOrCtor, descOrFunc, maybeDesc) {
    let domCtor = G.DOMException;
    let func = funcOrCtor;
    let description = descOrFunc;
    if (typeof descOrFunc === "function") {
      domCtor = funcOrCtor;
      func = descOrFunc;
      description = maybeDesc;
    }
    let threw = false;
    let err = null;
    try {
      func();
    } catch (e) {
      threw = true;
      err = e;
    }
    if (!threw) {
      fail(description, `assert_throws_dom: function did not throw (expected ${type})`);
    }
    checkDomException(err, type, domCtor, description, "assert_throws_dom");
  }

  function assert_throws_exactly(exception, func, description) {
    let threw = false;
    let err = null;
    try {
      func();
    } catch (e) {
      threw = true;
      err = e;
    }
    if (!threw) {
      fail(description, "assert_throws_exactly: function did not throw");
    }
    if (!sameValue(err, exception)) {
      fail(description, `assert_throws_exactly: threw ${format_value(err)}, expected ${format_value(exception)}`);
    }
  }

  function assert_unreached(description) {
    fail(description, "assert_unreached: Reached unreachable code");
  }

  function assert_implements(condition, description) {
    if (!condition) {
      throw new AssertionError(description || "Required Web Platform feature is not implemented");
    }
  }

  function assert_implements_optional(condition, description) {
    if (!condition) {
      throw new OptionalFeatureUnsupportedError(description || "Optional feature not supported");
    }
  }

  function promise_rejects_js(testObj, constructor, promise, description) {
    return Promise.resolve(promise).then(
      () => {
        assert_unreached(description ? `Should have rejected: ${description}` : "Promise resolved instead of rejecting");
      },
      (err) => {
        if (err === null || typeof err !== "object" || (!(err instanceof constructor) && err.constructor !== constructor)) {
          fail(
            description,
            `promise_rejects_js: promise rejected with ${format_value(err)}, expected ${constructor.name}`
          );
        }
      }
    );
  }

  function promise_rejects_dom(testObj, type, promiseOrCtor, descOrPromise, maybeDesc) {
    let domCtor = G.DOMException;
    let promise = promiseOrCtor;
    let description = descOrPromise;
    if (descOrPromise && typeof descOrPromise.then === "function") {
      domCtor = promiseOrCtor;
      promise = descOrPromise;
      description = maybeDesc;
    }
    return Promise.resolve(promise).then(
      () => {
        assert_unreached(description ? `Should have rejected: ${description}` : `Promise resolved instead of rejecting with ${type}`);
      },
      (err) => {
        checkDomException(err, type, domCtor, description, "promise_rejects_dom");
      }
    );
  }

  function promise_rejects_exactly(testObj, exception, promise, description) {
    return Promise.resolve(promise).then(
      () => {
        assert_unreached(description ? `Should have rejected: ${description}` : "Promise resolved instead of rejecting");
      },
      (err) => {
        if (!sameValue(err, exception)) {
          fail(description, `promise_rejects_exactly: rejected with ${format_value(err)}, expected ${format_value(exception)}`);
        }
      }
    );
  }

  // ---- Window load & uncaught error hooks ----
  if (G.GLOBAL.isWindow()) {
    const onWindowLoaded = () => {
      if (!settings.explicit_done) {
        allLoaded = true;
        checkComplete();
      }
    };
    if (G.document && G.document.readyState === "complete") {
      setTimeout(onWindowLoaded, 0);
    } else if (typeof G.addEventListener === "function") {
      G.addEventListener("load", onWindowLoaded, { once: true });
    }

    if (typeof G.addEventListener === "function") {
      G.addEventListener("error", (ev) => {
        if (settings.allow_uncaught_exception) return;
        harnessStatus.status = HARNESS_STATUS.ERROR;
        harnessStatus.message = (ev && (ev.message || (ev.error && ev.error.message))) || "Uncaught error";
      });
    }
  }

  const exportsMap = {
    Test,
    AssertionError,
    OptionalFeatureUnsupportedError,
    setup,
    test,
    async_test,
    promise_test,
    done,
    fetch_tests_from_worker,
    step_timeout,
    format_value,
    add_start_callback,
    add_test_state_callback,
    add_result_callback,
    add_completion_callback,
    assert_true,
    assert_false,
    assert_equals,
    assert_not_equals,
    assert_in_array,
    assert_array_equals,
    assert_array_approx_equals,
    assert_approx_equals,
    assert_less_than,
    assert_greater_than,
    assert_less_than_equal,
    assert_greater_than_equal,
    assert_regexp_match,
    assert_class_string,
    assert_own_property,
    assert_inherits,
    assert_readonly,
    assert_throws_js,
    assert_throws_dom,
    assert_throws_exactly,
    assert_unreached,
    assert_implements,
    assert_implements_optional,
    promise_rejects_js,
    promise_rejects_dom,
    promise_rejects_exactly,
  };

  for (const [k, v] of Object.entries(exportsMap)) {
    G[k] = v;
  }
})(typeof self !== "undefined" ? self : globalThis);
