import { execFile } from "node:child_process"
import { join } from "node:path"

const MAX_ROUNDS = 3
const MAX_OUTPUT = 20_000

// Resolves to the gate's output when it fails and undefined when it passes.
const runGate = (root) =>
  new Promise((resolve) => {
    execFile(join(root, "scripts/quality.sh"), { cwd: root, maxBuffer: Infinity }, (error, stdout, stderr) =>
      resolve(error ? stdout + stderr || error.message : undefined),
    )
  })

export default {
  id: "rust-quality",
  async setup(ctx) {
    const edited = new Set()
    const rounds = new Map()

    await ctx.tool.hook("execute.after", ({ tool, input, sessionID }) => {
      if (!["edit", "write", "patch"].includes(tool)) return
      if (/(\.rs|Cargo\.toml)$/m.test(input.path ?? input.patchText)) edited.add(sessionID)
    })

    const check = async (sessionID) => {
      if (!edited.delete(sessionID)) return
      const output = await runGate(ctx.location.project.directory)
      const round = (rounds.get(sessionID) ?? 0) + 1
      // The cap stops a session that cannot fix a finding from looping forever.
      if (output === undefined || round > MAX_ROUNDS) return void rounds.delete(sessionID)
      rounds.set(sessionID, round)
      await ctx.session.synthetic({
        sessionID,
        description: `Rust quality gate failed (round ${round}/${MAX_ROUNDS})`,
        text: [
          "scripts/quality.sh failed on the Rust code in this checkout. Fix the code you changed.",
          "Do not loosen lint levels, limits or the script. If a finding is wrong, use",
          '#[expect(lint, reason = "...")] on the smallest item and tell the user.',
          "",
          output.slice(0, MAX_OUTPUT),
        ].join("\n"),
      })
    }

    const controller = new AbortController()
    const events = ctx.event.subscribe({ types: ["session.execution.succeeded"], signal: controller.signal })
    void (async () => {
      for await (const event of events) {
        // One failed check must not end the loop for every other session.
        await check(event.data.sessionID).catch((error) => console.error("rust-quality:", error))
      }
    })().catch((error) => {
      if (!controller.signal.aborted) console.error("rust-quality:", error)
    })
    return () => controller.abort()
  },
}
