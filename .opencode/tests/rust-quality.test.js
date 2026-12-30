import assert from "node:assert/strict"
import { mkdtempSync, mkdirSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { test } from "node:test"
import plugin from "../plugins/rust-quality.js"

// Runs `turns` (each a list of tool calls) through the plugin and returns the messages it sent.
async function run(gate, turns) {
  const directory = mkdtempSync(join(tmpdir(), "rust-quality-"))
  mkdirSync(join(directory, "scripts"))
  writeFileSync(join(directory, "scripts/quality.sh"), `#!/bin/sh\n${gate}\n`, { mode: 0o755 })

  const sent = []
  let afterTool
  let finished
  const done = new Promise((resolve) => (finished = resolve))
  await plugin.setup({
    location: { project: { directory } },
    tool: { hook: async (_name, callback) => (afterTool = callback) },
    session: { synthetic: async (message) => sent.push(message) },
    event: {
      async *subscribe() {
        for (const calls of turns) {
          for (const [tool, input] of calls) afterTool({ tool, input, status: "completed", sessionID: "ses_1" })
          yield { type: "session.execution.succeeded", data: { sessionID: "ses_1" } }
        }
        finished()
      },
    },
  })
  await done
  return sent
}

const edit = [["edit", { path: "/repo/src/main.rs" }]]

test("sends gate output back to the session that edited Rust", async () => {
  const [message, ...rest] = await run("echo 'too nested'; echo 'on stderr' >&2; exit 1", [edit])
  assert.equal(message.sessionID, "ses_1")
  assert.match(message.text, /too nested/)
  assert.match(message.text, /on stderr/)
  assert.equal(rest.length, 0)
})

test("sees Rust files inside a patch", async () => {
  const patchText = "*** Begin Patch\n*** Update File: src/main.rs\n@@\n-a\n+b\n*** End Patch"
  assert.equal((await run("exit 1", [[["patch", { patchText }]]])).length, 1)
})

test("stays silent when the gate passes", async () => {
  assert.deepEqual(await run("exit 0", [edit]), [])
})

test("does not run for turns without Rust edits", async () => {
  const turns = [[["read", { path: "/repo/src/main.rs" }]], [["edit", { path: "/repo/README.md" }]]]
  assert.deepEqual(await run("exit 1", turns), [])
})

test("stops after three failed rounds, then starts over", async () => {
  assert.equal((await run("exit 1", [edit, edit, edit, edit])).length, 3)
  assert.equal((await run("exit 1", [edit, edit, edit, edit, edit])).length, 4)
})
