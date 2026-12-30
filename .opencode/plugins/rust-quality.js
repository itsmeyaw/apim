import { execFile } from "node:child_process"
import { stat } from "node:fs/promises"
import { join } from "node:path"
import { promisify } from "node:util"

const MAX_ROUNDS = 3
const MAX_OUTPUT = 20_000

// Resolves to the gate's output when it fails and undefined when it passes.
const runGate = (root) =>
  new Promise((resolve) => {
    execFile(join(root, "scripts/quality.sh"), { cwd: root, maxBuffer: Infinity }, (error, stdout, stderr) =>
      resolve(error ? stdout + stderr || error.message : undefined),
    )
  })

const rustChangedSince = async (root, time) => {
  const args = ["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "*.rs", "*Cargo.toml"]
  const { stdout } = await promisify(execFile)("git", args, { cwd: root, maxBuffer: Infinity })
  const files = stdout.split("\0").filter(Boolean)
  // A tracked file the command deleted has no mtime.
  const times = await Promise.all(files.map((file) => stat(join(root, file)).then((s) => s.mtimeMs, () => 0)))
  return times.some((mtime) => mtime >= time)
}

export default {
  id: "rust-quality",
  async setup(ctx) {
    const root = ctx.location.project.directory
    const edited = new Set()
    const rounds = new Map()
    const shellStarts = new Map()

    await ctx.tool.hook("execute.before", ({ tool, id }) => {
      if (tool === "shell") shellStarts.set(id, Date.now())
    })

    await ctx.tool.hook("execute.after", async ({ tool, input, id, sessionID }) => {
      if (tool === "shell") {
        const start = shellStarts.get(id)
        shellStarts.delete(id)
        if (await rustChangedSince(root, start).catch(() => false)) edited.add(sessionID)
      } else if (["edit", "write", "patch"].includes(tool)) {
        if (/(\.rs|Cargo\.toml)$/m.test(input.path ?? input.patchText)) edited.add(sessionID)
      }
    })

    const check = async (sessionID) => {
      if (!edited.delete(sessionID)) return
      const output = await runGate(root)
      if (output === undefined) return void rounds.delete(sessionID)
      const round = (rounds.get(sessionID) ?? 0) + 1
      // Past the cap, report without waking the agent, so an unfixable finding cannot loop forever.
      const resume = round <= MAX_ROUNDS
      if (resume) rounds.set(sessionID, round)
      else rounds.delete(sessionID)
      await ctx.session.synthetic({
        sessionID,
        resume,
        description: resume
          ? `Rust quality gate failed (round ${round}/${MAX_ROUNDS})`
          : `Rust quality gate still fails after ${MAX_ROUNDS} rounds`,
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
