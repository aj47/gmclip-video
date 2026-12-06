// While an agent edits (decision 0059, cursors removed): every `committed` event on the
// project scope names its author (`run:<id>`). While a run has committed within
// [`SETTLE_MS`], a cut that does not plan is its half-made edit, not an error.
import { createSignal } from "solid-js";
import { actions } from "./actions";

/** An agent is "working" for this long after its last commit (errors from a half-made
 * edit wait this out before they are shown). */
export const SETTLE_MS = 4000;

/** "agent:session-thread-a" / "local:session-thread-a" → "thread-a"; "agent:claude-code" → "claude-code". */
export function nameOf(identity: string): string {
  const tail = identity.includes(":") ? identity.slice(identity.indexOf(":") + 1) : identity;
  return tail.replace(/^session-/, "") || "Agent";
}

/** The project an agent is editing now: set by its commits, cleared [`SETTLE_MS`] after the
 * last one. While it is set, a cut that does not plan is a half-made edit, not an error. */
export const [agentEditing, setAgentEditing] = createSignal<string | null>(null);
/** The name of the run that committed last (History's label for it, once known). */
export const [lastAgent, setLastAgent] = createSignal<string | null>(null);
let lastRun: string | null = null;
let settleTimer: ReturnType<typeof setTimeout> | undefined;
const settled = new Set<() => void>();
/** Runs `f` each time the agents go quiet (what was held back while they worked is decided then). */
export function onSettled(f: () => void): () => void {
  settled.add(f);
  return () => settled.delete(f);
}

const names = new Map<string, string>();
/** Who a run is: History's row for it (the run's own identity, never the event's text). */
async function nameRun(project: string, cut: string | null, run: string) {
  const known = names.get(run);
  if (known) return setLastAgent(known);
  if (!cut) return;
  try {
    const h = await actions.historyList(project, cut);
    const id = run.replace(/^run:/, "");
    const row = h.versions.find((v) => v.run === id && v.run_by);
    if (!row?.run_by) return;
    const label = row.run_label && row.run_label !== "implicit" ? row.run_label : null;
    const name = label ?? nameOf(row.run_by);
    names.set(run, name);
    if (lastRun === run) setLastAgent(name);
  } catch {
    // unnamed: the cut's own `agent_working` names it
  }
}

type Commit = { by: string };

/** One batch of the project scope's events: notes that an agent committed. */
export function noteCommits(project: string, cut: string | null, events: readonly Commit[]) {
  let run: string | null = null;
  for (const e of events) if (e.by.startsWith("run:")) run = e.by;
  if (!run) return;
  if (run !== lastRun) {
    lastRun = run;
    setLastAgent(names.get(run) ?? null);
    void nameRun(project, cut, run);
  }
  setAgentEditing(project);
  clearTimeout(settleTimer);
  settleTimer = setTimeout(() => {
    setAgentEditing(null);
    for (const f of settled) f();
  }, SETTLE_MS);
}

/** Forgets the agent at work (the cut on screen changed). */
export function clearPresence() {
  clearTimeout(settleTimer);
  lastRun = null;
  setLastAgent(null);
  setAgentEditing(null);
}
