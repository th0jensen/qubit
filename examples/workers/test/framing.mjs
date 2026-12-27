import assert from "node:assert/strict";

// Run against both live servers on a fresh socket (subscription ID 1).
export async function checkFraming(api) {
  const seen = [];
  await new Promise((resolve, reject) => {
    api.events.subscribe({
      on_data: value => seen.push(value),
      on_error: error => { seen.push(error); reject(error); },
      on_end: () => { seen.push("end"); resolve(); },
    });
  });
  assert.equal(await api.events_unsub.query(1), false);
  assert.deepEqual(seen, [
    { close_stream: 1, count: 0 },
    { close_stream: 1, count: 1, error: { code: -32603, message: "Internal error" } },
    "end",
  ]);
}
