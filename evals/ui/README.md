# Evaluate Slabs UI guidance

This harness compares generated UI **behavior** with and without `build-ui` guidance.
It is a pure-Rust (`publish = false`) workspace crate (`slabs-ui-eval`) using an
installed Chromium browser; it does not install or invoke Python, Node, npm,
Playwright, or an agent provider. It runs on macOS and Linux. Set `CHROME_BIN` if
Chrome/Chromium is not found automatically. Cargo needs the normal Slabs dependencies
available locally or registry access.

Four deliberately bounded tasks cover a keyboard-operated dialog, server validation,
responsive navigation, and an SSE list. Trial markup is compiled through `slabs-html`
and Maud. A local Axum server supplies genuine 422/200 form responses and SSE
frames. This isolates frontend guidance from unrelated authentication/database work;
it is not an evaluation of complete Slabs applications or backend correctness.

## Run

Run the bundled HTMX SSE history regression test separately on a machine with Chrome.
It navigates Back and Forward through cached pages, checks that both nested streams
close and reopen once, and verifies that a stream ended by `sse-close` stays closed.
A full page reload fails this check.

```sh
cargo test -p slabs-ui-eval sse_history -- --ignored
```

First calibrate the grader against complete implementations and incomplete baselines:

```sh
cargo test -p slabs-ui-eval
cargo run -p slabs-ui-eval -- calibrate /tmp/slabs-ui-calibration
```

Use a new output directory each run. Calibration succeeds only when all four golden
implementations pass and all four baselines compile but fail behavioral grading.
It additionally exercises the reusable `ui-checks.js` helpers with both valid DOM
and deliberately broken dialog names, error references, overflow, and motion.
Golden code is authored test material, not an agent result.

Prepare paired trials (one sample means eight isolated trial directories):

```sh
cargo run -p slabs-ui-eval -- prepare /tmp/slabs-ui-trials --samples 3
# Or one task first:
cargo run -p slabs-ui-eval -- prepare /tmp/slabs-dialog-trials --task dialog
```

For each directory, start a **fresh agent session** with no conversation history and
use this prompt, substituting the absolute trial path:

> Work only in TRIAL_PATH. Read AGENTS.md and PROMPT.md there and implement the task.
> Do not inspect other trials, the evaluation harness, or golden fixtures.
> Do not change Cargo.toml, trial.json, AGENTS.md, PROMPT.md, or installed guidance.
> Write the implementation to src/main.rs, assets/app.css, and assets/app.js.

Both conditions receive identical task text and base framework context. Only the
guided condition receives the skill and recipes. Prepare trials **outside this
repository** so ancestor AGENTS.md does not leak the guidance. The condition is not
blinded to the agent. Filesystem isolation depends on your agent runner: use its
sandbox to enforce the permitted files if needed. The grader is for cooperative
coding evaluations, not adversarial submissions. Never give the agent golden
fixtures or the grader. Pin the same agent/model/version/settings and time budget,
record them in each trial's `agent.json` (for example
`{"provider":"codex","model":"...","settings":{},"time_budget_seconds":300}`),
and follow the randomized order printed by `prepare`. The grader copies optional
agent metadata into results; missing metadata must be supplied before comparing
models or claiming an effectiveness result.

After generation, grade each trial independently:

```sh
cargo run -p slabs-ui-eval -- grade /tmp/slabs-dialog-trials/dialog-0-guided
cargo run -p slabs-ui-eval -- grade /tmp/slabs-dialog-trials/dialog-0-unguided
cargo run -p slabs-ui-eval -- report /tmp/slabs-dialog-trials
```

`grade` exits nonzero on failures and writes `result.json`, including every browser
assertion, compiler/browser failures, browser version, source hashes, guidance
hashes, optional agent metadata, and application JavaScript bytes. It records the
actual dependency source fingerprint at grading (including uncommitted changes),
the harness/helper/vendor hashes, and the resolved Cargo lockfile hash. Preparing
trials seeds their dependency lockfile from the framework lockfile. Each trial has a distinct renderer binary name so cached Cargo builds cannot reuse
another trial's output; a shared build lock serializes compilation. Chrome runs with a fresh
profile and is stopped on completion; no existing browser session is reused.

The report includes only complete guided/unguided pairs with matching task prompts
and framework revisions/source fingerprints, grader, helper, and vendored scripts.
It rejects duplicate results and reports incomplete pairs. Changed installed
guidance or prompt files are rejected before grading.
JavaScript bytes are descriptive: less code is not automatically better, and the
harness cannot determine whether every line is necessary. Inspect code for needless
libraries, duplicated state, and unsupported features separately. Record failed
runs rather than silently discarding them. Repeated paired trials across agents
are needed before drawing conclusions about guidance effectiveness.

## What is tested

- **Dialog:** real CDP Enter/Escape input, modal focus, accessible name, focus return,
  Cancel, and continued operation after replacing the trigger DOM node.
- **Form:** associated label, no initial error, real invalid POST/422 response,
  invalid state, exact error association, native required validation, useful focus,
  and successful subsequent save. Server request logs must record both submissions.
- **Navigation:** mobile opening/Escape, expanded state, desktop links, 200% root
  text size, reduced-motion styles, and usable links with page JavaScript disabled.
- **Live updates:** an actual SSE event appends once, preserves the draft and focus,
  updates the original pre-existing polite status node, and offers a normal reload
  link. The server must have delivered the SSE event.

These checks do not prove screen-reader output, contrast, full WCAG conformance,
Safari/Firefox compatibility, or arbitrary application security. The responsive
test enlarges root text; it is not a substitute for testing browser zoom. The
trigger replacement exercises event lifecycle behavior but is not itself an HTMX
request. Follow up on real reference-app flows and the supported browser matrix.

Task selectors and response contracts are public in PROMPT.md so the grader can
observe a comparable result without constraining the precise CSS or JS solution.
When adding a task, first add an independently correct golden implementation and a
broken baseline, then test positive and negative behavior before comparing agents.

The guided/unguided comparison and calibration approach is inspired by
[Modern Web Guidance](https://github.com/GoogleChrome/modern-web-guidance-src).
The Slabs task fixtures, runner, and graders here are original project code.
