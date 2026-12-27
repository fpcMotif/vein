/*---
esid: sec-error-objects
description: >
  Standard Error hierarchy, Error cause option ({ cause }) non-enumerability and chaining,
  AggregateError iterable errors consumption and cause, and custom Error subclassing.
features: [error-cause, AggregateError]
---*/

// 1. Standard native Error constructors, prototype chain, and invocation with/without `new`
const NativeErrors = [
  [Error, "Error"],
  [TypeError, "TypeError"],
  [RangeError, "RangeError"],
  [ReferenceError, "ReferenceError"],
  [SyntaxError, "SyntaxError"],
  [URIError, "URIError"],
  [EvalError, "EvalError"],
];

for (const [Ctor, expectedName] of NativeErrors) {
  const withNew = new Ctor("msg-" + expectedName);
  const withoutNew = Ctor("msg-" + expectedName);
  assert.sameValue(withNew instanceof Ctor, true, `${expectedName} with new is instance of ${expectedName}`);
  assert.sameValue(withNew instanceof Error, true, `${expectedName} inherits from Error`);
  assert.sameValue(withoutNew instanceof Ctor, true, `${expectedName}() without new produces instance`);
  assert.sameValue(withNew.name, expectedName, `${expectedName}.prototype.name`);
  assert.sameValue(withNew.message, "msg-" + expectedName, `${expectedName} message property`);
  assert.sameValue(
    Object.getOwnPropertyDescriptor(withNew, "message").enumerable,
    false,
    `${expectedName}.message is non-enumerable`
  );
}

// Empty message omission vs explicit undefined
const emptyErr = new Error();
assert.sameValue(emptyErr.message, "", "new Error() defaults message to empty string");
assert.sameValue(Object.hasOwn(emptyErr, "message"), false, "new Error() omits own 'message' property");
const undefErr = new Error(undefined);
assert.sameValue(Object.hasOwn(undefErr, "message"), false, "new Error(undefined) omits own 'message' property");

// 2. Error `{ cause }` option across Error subclasses (including falsy/undefined cause values!)
const rootCause = new URIError("malformed percent escape");
const midCause = new TypeError("failed decoding parameter", { cause: rootCause });
const topErr = new Error("request pipeline failed", { cause: midCause });

assert.sameValue(topErr.cause, midCause, "Top error exposes immediate cause");
assert.sameValue(topErr.cause.cause, rootCause, "Chained Error.cause traversal");
const causeDesc = Object.getOwnPropertyDescriptor(topErr, "cause");
assert.sameValue(causeDesc.writable, true, "Error cause descriptor is writable");
assert.sameValue(causeDesc.enumerable, false, "Error cause descriptor is non-enumerable");
assert.sameValue(causeDesc.configurable, true, "Error cause descriptor is configurable");

// `{ cause: undefined }` and `{ cause: null }` still install own `cause` property when `"cause" in options`!
const explicitUndefCause = new RangeError("bad index", { cause: undefined });
assert.sameValue(Object.hasOwn(explicitUndefCause, "cause"), true, "{ cause: undefined } installs own cause property");
assert.sameValue(explicitUndefCause.cause, undefined, "Explicit undefined cause preserved");

const primitiveOptErr = new Error("primitive options ignored", "not-an-options-object");
assert.sameValue(Object.hasOwn(primitiveOptErr, "cause"), false, "Non-object second argument does not install cause");

// 3. AggregateError: consumes arbitrary iterable into own `.errors` array + supports `{ cause }`
function* errorGenerator() {
  yield new TypeError("e1");
  yield "string-error-2";
  yield 404;
}
const agg = new AggregateError(errorGenerator(), "multiple failures", { cause: "batch-job" });
assert.sameValue(agg instanceof AggregateError, true, "agg instanceof AggregateError");
assert.sameValue(agg instanceof Error, true, "AggregateError inherits from Error");
assert.sameValue(agg.name, "AggregateError", "AggregateError.prototype.name");
assert.sameValue(agg.message, "multiple failures", "AggregateError message");
assert.sameValue(agg.cause, "batch-job", "AggregateError supports { cause }");
assert.sameValue(Array.isArray(agg.errors), true, "agg.errors is a fresh Array");
assert.sameValue(agg.errors.length, 3, "Generator iterable consumed into agg.errors");
assert.sameValue(agg.errors[0] instanceof TypeError, true, "First inner error preserved");
assert.sameValue(agg.errors[1], "string-error-2", "Second inner error preserved");
assert.sameValue(agg.errors[2], 404, "Third inner error preserved");
assert.sameValue(
  Object.getOwnPropertyDescriptor(agg, "errors").enumerable,
  false,
  "AggregateError own `errors` property is non-enumerable"
);

assert.throws(TypeError, () => {
  new AggregateError(null, "not iterable");
}, "AggregateError throws TypeError when first argument is not iterable");

// 4. Custom Error subclassing
class DatabaseQueryError extends Error {
  constructor(sql, code, options) {
    super(`Query failed [${code}]: ${sql}`, options);
    this.name = "DatabaseQueryError";
    this.sql = sql;
    this.code = code;
  }
}
const dbErr = new DatabaseQueryError("SELECT * FROM t", "E_SYNTAX", { cause: rootCause });
assert.sameValue(dbErr instanceof DatabaseQueryError, true, "Custom subclass instanceof own class");
assert.sameValue(dbErr instanceof Error, true, "Custom subclass instanceof Error");
assert.sameValue(dbErr.code, "E_SYNTAX", "Custom field preserved on Error subclass");
assert.sameValue(dbErr.cause, rootCause, "super(msg, options) forwards Error cause");
assert.sameValue(dbErr.toString(), "DatabaseQueryError: Query failed [E_SYNTAX]: SELECT * FROM t", "Error.prototype.toString uses custom name and message");
