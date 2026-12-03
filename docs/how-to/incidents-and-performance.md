# Track incidents, bug reports, and performance

Slabs captures runtime errors, slow routes, slow jobs, and user bug reports into one SQLite or PostgreSQL table (`slabs_incidents`) with zero external services. Every record points to a single file (`slabs/<feature>/<action>.rs` or `jobs/<name>.rs`) so humans and coding agents can inspect and fix the owning Transaction Script directly.

## One unified incident inbox (`slabs_incidents` / `slabs.incident.v1`)

Every runtime signal writes to `slabs_incidents` using the `slabs.incident.v1` schema:

| Category | `kind` values | Trigger |
| --- | --- | --- |
| Runtime crashes | `http_5xx`, `panic`, `job_dead`, `client_error` | Unhandled 5xx response, caught handler panic, dead-lettered background job, or browser error posted to `/_slabs/client-errors`. |
| Performance bottlenecks | `slow_request`, `slow_job` | HTTP request or background job exceeding its millisecond latency threshold. |
| User bug reports | `user_bug_report` | Multipart report submitted from the built-in widget to `POST /_slabs/bug-reports`. |

Each incident hashes its `kind`, `source_file`, route, and normalized error into a deterministic `fingerprint` and moves through four lifecycle states (`open`, `in_progress`, `resolved`, and `ignored`):

- Repeating an `open` or `in_progress` incident increments `occurrences`, updates `last_seen_at`, and appends to `recent_occurrences_json` without creating duplicate rows or overwriting the active assignee.
- Repeating a `resolved` incident re-opens it to `open`, clears `resolved_in_sha` and `assignee`, and keeps any linked external tracker ticket on the row.
- Repeating an `ignored` incident increments `occurrences`, updates `last_seen_at`, and appends to `recent_occurrences_json` without re-opening it or sending webhook alerts.
- Every row carries `source_file`, `route_pattern`, `git_sha`, `context_json`, `detail`, `repro_hint`, `recent_occurrences_json`, and optional `assignee`, `external_issue_key`, and `external_issue_url` fields pointing directly to the owning `slabs/<feature>/<action>.rs` or `jobs/<name>.rs` file.

### Pinpoint regressions with recent occurrence history

Each incident stores a capped 10-entry JSON ring buffer in `recent_occurrences_json`. Every time a matching fingerprint fires, Slabs appends an entry with four fields and drops the oldest entry once the list exceeds 10 items:

```json
[
  {
    "seen_at": "2026-12-03T01:12:08.412019Z",
    "git_sha": "8a4f2c1",
    "request_id": "req_01JXYZ9A2B3C4D5E6F7G8H9J0K",
    "latency_ms": 642
  }
]
```

Inspecting `recent_occurrences_json` shows the exact deploy `git_sha` where a crash or latency regression first appeared, along with the `request_id` and `latency_ms` of the last 10 hits.

## Enable the per-slab user bug reporter

The user bug reporter is gated by environment configuration and opted in per view so you control exactly which pages show it.

### 1. Configure environment variables

| Variable | Default | Effect |
| --- | --- | --- |
| `SLABS_BUG_REPORTER` | `true` in `development` and `staging`; `false` in `production` and `test` | Enables `POST /_slabs/bug-reports` and sets `ctx.config.bug_reporter_enabled`. |
| `SLABS_BUG_REPORTER_ANONYMOUS` | `false` | Requires an authenticated session by default. Set to `true` to allow unauthenticated submissions. |

### 2. Mount the widget in a slab view

Add one explicit line inside any Maud template:

```rust
use slabs::prelude::*;

pub fn render_page(ctx: &AppCtx, session: &Session) -> Markup {
    let csrf = html::csrf_token(&ctx.auth, &session.id);

    html! {
        main {
            h1 { "Billing settings" }
            // Page content...
        }
        (html::bug_report_widget(ctx.config.bug_reporter_enabled, file!(), Some(&csrf)))
    }
}
```

When `ctx.config.bug_reporter_enabled` is `false`, `html::bug_report_widget` returns empty markup with zero HTML or JavaScript. Use `html::bug_report_widget_with_label` to change the button text.

When enabled, the widget loads `/_slabs/vendor/slabs-bug-report.js` with zero inline scripts and opens a native `<dialog>` form that submits to `POST /_slabs/bug-reports` (rate-limited at 10 requests per 300 seconds):

- Captures a description (up to 4,000 characters) and up to 3 file attachments.
- Includes a default-checked page screenshot that omits the bug reporter dialog itself.
- Attaches viewport size, current path, recent client error buffer, `source_file` from `file!()`, and the server-side user ID from the active session.
- Stores screenshots and attachments safely in `ctx.storage` and links their blob IDs on the resulting `user_bug_report` incident.

## Measure per-route performance and catch query scans

### 1. Inspect fixed-bucket latency histograms at `/_slabs/metrics`

Slabs tracks request counts, 5xx counts, slow request counts, and fixed-bucket `p50`, `p95`, and `p99` latency histograms per route, mapped directly to `source_file`. Request Prometheus text format by default, or pass `Accept: application/json` for structured JSON:

```bash
curl -H "Authorization: Bearer $SLABS_METRICS_TOKEN" \
     -H "Accept: application/json" \
     https://app.example.com/_slabs/metrics
```

Tune slow-operation thresholds with environment variables:

| Variable | Default | Effect |
| --- | --- | --- |
| `SLABS_SLOW_REQUEST_MS` | `500` | Records a `slow_request` incident when a non-streaming HTTP request meets or exceeds this duration in milliseconds. Excludes `/_slabs/*`, SSE, and WebSocket upgrades. |
| `SLABS_SLOW_JOB_MS` | `5000` | Records a `slow_job` incident when a background job meets or exceeds this duration in milliseconds. |

### 2. Assert indexed query plans in co-located tests

Call `Db::explain_query_plan` inside a slab's `#[cfg(test)] mod tests` block to run SQLite `EXPLAIN QUERY PLAN` against a read-only `SELECT` or `WITH` statement and fail CI if a query regresses to a full table `SCAN`:

```rust
#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn messages_query_uses_room_index() {
        let app = crate::test_app().await;
        let plan = app
            .ctx
            .db
            .explain_query_plan(
                "SELECT id, body FROM messages WHERE room_id = 'room_1' ORDER BY created_at DESC LIMIT 50",
            )
            .await
            .unwrap();

        assert!(
            plan.iter().any(|line| line.contains("USING INDEX")),
            "expected indexed lookup, got plan: {plan:?}"
        );
        assert!(
            !plan.iter().any(|line| line.starts_with("SCAN ")),
            "unexpected full table scan: {plan:?}"
        );
    }
}
```

## Share incidents with humans, trackers, and AI agents

### 1. Admin dashboard (`GET /_slabs/incidents/ui`)

Browse `open`, `in_progress`, `resolved`, and `ignored` incidents, inspect `recent_occurrences_json` history and linked external tickets, download bug report screenshots and attachments (`GET /_slabs/incidents/{id}/attachments/{blob_id}`), and run lifecycle actions from the built-in HTML dashboard at `GET /_slabs/incidents/ui`.

Access is allowed in three ways:

- An authenticated admin session cookie.
- A constant-time `Authorization: Bearer $SLABS_METRICS_TOKEN` header.
- Local requests in `development` or `test` mode.

### 2. Claim incidents atomically across parallel agents

When multiple coding agents poll the same incident inbox, each agent claims an incident before opening a branch or pull request:

```bash
# Claim via CLI
slabs incidents claim inc_01JXYZ... --assignee codex-worker-2

# Or claim directly over HTTP
curl -X POST \
     -H "Authorization: Bearer $SLABS_METRICS_TOKEN" \
     -H "Content-Type: application/json" \
     -d '{"assignee":"codex-worker-2"}' \
     https://app.example.com/_slabs/incidents/inc_01JXYZ.../claim
```

`POST /_slabs/incidents/{id}/claim` atomically updates an `open` row (`WHERE id = ? AND status = 'open'`) to `in_progress` and stores `assignee`. If another agent already claimed the incident (or its status is no longer `open`), Slabs rejects the second claim with `409 Conflict`, preventing duplicate parallel agent pull requests for the same bug.

| Status | Meaning | Next transitions |
| --- | --- | --- |
| `open` | Unassigned incident waiting for triage or an agent claim. | `in_progress` (claim), `resolved`, `ignored` |
| `in_progress` | Claimed by a human or coding agent working on a fix. | `resolved`, `ignored` |
| `resolved` | Fixed and optionally tagged with `resolved_in_sha`. Re-opens to `open` if the same fingerprint recurs. | `open` (on recurrence) |
| `ignored` | Silenced noise that stays `ignored` even if the same fingerprint fires again. | `resolved` or manual re-open |

### 3. Link external trackers and ignore noise

Attach an external Linear, Jira, or GitHub Issues ticket to an incident row with `POST /_slabs/incidents/{id}/link` or `slabs incidents link`:

```bash
# Link via CLI
slabs incidents link inc_01JXYZ... \
  --key ENG-142 \
  --issue-url https://linear.app/acme/issue/ENG-142

# Or link directly over HTTP
curl -X POST \
     -H "Authorization: Bearer $SLABS_METRICS_TOKEN" \
     -H "Content-Type: application/json" \
     -d '{"external_issue_key":"ENG-142","external_issue_url":"https://linear.app/acme/issue/ENG-142"}' \
     https://app.example.com/_slabs/incidents/inc_01JXYZ.../link
```

Slabs validates that `external_issue_url` uses `http://` or `https://` and persists `external_issue_key` and `external_issue_url` on the fingerprinted row across re-opens. When a resolved incident recurs, webhook consumers and sync scripts read those two fields and update the original ticket instead of filing a second issue for the same fingerprint.

To silence expected noise (for example scanner probes or known upstream timeouts) without deleting audit history, mark the incident `ignored`:

```bash
# Ignore via CLI
slabs incidents ignore inc_01JXYZ...

# Or ignore directly over HTTP
curl -X POST \
     -H "Authorization: Bearer $SLABS_METRICS_TOKEN" \
     https://app.example.com/_slabs/incidents/inc_01JXYZ.../ignore
```

### 4. Signed `slabs.incident.v1` webhooks

Forward incident lifecycle events to Linear, Jira, GitHub Issues, or an automated agent runner by setting two environment variables:

```bash
export SLABS_INCIDENT_WEBHOOK_URL="https://hooks.example.com/slabs-incidents"
export SLABS_INCIDENT_WEBHOOK_SECRET="replace-with-a-random-32-byte-secret"
```

Slabs sends an SSRF-validated `POST` request on `incident.opened`, `incident.reopened`, `incident.assigned`, and `incident.resolved` (skipping noisy occurrence increments on already-open or `ignored` incidents) with these headers:

- `X-Slabs-Protocol: slabs.incident.v1`
- `X-Slabs-Event: incident.opened | incident.reopened | incident.assigned | incident.resolved`
- `X-Slabs-Signature: sha256=<hmac-sha256-hex>` (sent when `SLABS_INCIDENT_WEBHOOK_SECRET` is set)

When `external_issue_key` and `external_issue_url` are linked on the incident, both fields travel in the webhook payload so downstream trackers update the existing ticket on re-open and resolution.

### 5. Built-in `slabs mcp` stdio server for AI coding agents

The `slabs` CLI ships a zero-dependency stdio MCP server (`slabs mcp`) that speaks JSON-RPC over stdin and stdout and proxies directly to your app's `/_slabs/incidents` and `/_slabs/metrics` endpoints. Point Claude Code, Cursor, Codex, or T3 Code at `slabs mcp` with `SLABS_URL` and `SLABS_METRICS_TOKEN`:

```json
{
  "mcpServers": {
    "slabs": {
      "command": "slabs",
      "args": ["mcp"],
      "env": {
        "SLABS_URL": "https://app.example.com",
        "SLABS_METRICS_TOKEN": "replace-with-metrics-token"
      }
    }
  }
}
```

`slabs mcp` exposes five tools with zero extra binaries or sidecars:

| Tool | Action |
| --- | --- |
| `list_incidents` | List incidents filtered by lifecycle status (`open`, `in_progress`, `resolved`, `ignored`, `all`) and limit. |
| `get_incident` | Read one incident's full record, including `source_file`, `repro_hint`, `recent_occurrences_json`, and external issue link fields. |
| `claim_incident` | Atomically claim an `open` incident for an assignee before editing code so parallel agents do not collide. |
| `resolve_incident` | Mark an incident `resolved` with an optional `resolved_in_sha` after deploying the fix. |
| `list_slow_routes` | Return per-route `p50`, `p95`, and `p99` latency metrics mapped to `source_file` from `/_slabs/metrics`. |

### 6. CLI and `fix-incident` agent skill

Engineers and scripts can run the same incident lifecycle directly from the terminal using `SLABS_URL` and `SLABS_METRICS_TOKEN` (or `--url` and `--token`):

```bash
# List open incidents (add --json for scripts and agents)
slabs incidents list --json

# Inspect per-route p50/p95/p99 latency, job queue stats, and open incident count
slabs incidents perf --json

# Read full metadata, source_file, context_json, detail, repro_hint, and recent_occurrences_json
slabs incidents show inc_01JXYZ...

# Atomically claim an incident before starting a fix
slabs incidents claim inc_01JXYZ... --assignee agent-1

# Link a Linear, Jira, or GitHub Issues ticket to preserve one ticket per fingerprint
slabs incidents link inc_01JXYZ... --key ENG-142 --issue-url https://linear.app/acme/issue/ENG-142

# Silence a noisy incident without deleting its row
slabs incidents ignore inc_01JXYZ...

# Mark an incident resolved after deploying the fix
slabs incidents resolve inc_01JXYZ... --sha 8a4f2c1
```

Pair these commands or `slabs mcp` with [`skills/fix-incident/SKILL.md`](agent-skills.md) so a coding agent claims the open incident, inspects `recent_occurrences_json`, opens only `source_file` and `schema.sql`, writes a failing co-located regression test, implements the fix, runs `slabs check`, and resolves the incident with the deployed commit SHA.
