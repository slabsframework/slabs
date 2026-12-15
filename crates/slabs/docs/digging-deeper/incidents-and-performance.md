# Track incidents, bug reports, and performance

Slabs records runtime crashes, dead-letter jobs, slow routes, slow jobs, and user bug reports in one SQLite table (`slabs_incidents`) with zero external services. Every incident maps to one `source_file` (`slabs/<feature>/<action>.rs` or `jobs/<name>.rs`), and matching `tracing` logs carry `slab_file` so humans and agents jump straight to the owning file.

## Active failures inbox (`slabs_incidents`)

| Category | `kind` values | Trigger |
| --- | --- | --- |
| Crashes | `http_5xx`, `panic`, `job_dead` | Unhandled 5xx, caught handler panic, or dead-lettered job. |
| Performance | `slow_request`, `slow_job` | Request or job exceeding `SLABS_SLOW_REQUEST_MS` (`500`) or `SLABS_SLOW_JOB_MS` (`5000`). |
| Bug reports | `user_bug_report` | Submitted via `slabs/support/report_bug.rs` (`slabs new bug-report`). |

Each incident hashes `(kind, source_file, route_pattern, normalized_error)` into a deterministic `fingerprint` and moves across `open`, `resolved`, and `reopened`:

- Repeating an `open` or `reopened` incident increments `occurrences`, updates `last_seen_at`, and appends to `recent_occurrences_json` (a 10-entry ring buffer of `seen_at`, `git_sha`, `request_id`, and `latency_ms`) without duplicate rows or repeat alerts.
- Repeating a `resolved` incident reopens it, clears `resolved_in_sha`, and dispatches `incident.reopened` alerts.
- `status=active` (the default) returns `open` and `reopened` rows ordered by `last_seen_at DESC`.
- Automatic hourly housekeeping closes inactive incidents after `SLABS_INCIDENT_STALE_DAYS` (default `30`; `0` disables) and deletes `bug_report` blobs belonging to stale resolved incidents (plus orphaned uploads older than 1 hour).
- `GET /_slabs/incidents/{id}` computes `repro_hint` and a ready-to-paste `repro_test` Rust skeleton dynamically.

## Generate a user-owned bug report slab

Slabs does not ship a third-party widget or client JS bundle. Generate an editable slab in your own repo:

```bash
slabs new bug-report
```

This creates `slabs/support/report_bug.rs` without editing any existing file:

- Zero-JS HTML/HTMX multipart form accepting a description and up to 3 attachments (`PNG`, `JPEG`, `WebP`, `GIF`, `TXT`, `LOG`; 5 MiB per file, 10 MiB total, 11 MiB route cap).
- Server-side magic-byte verification, 250 MiB `bug_report` scope budget (`ctx.storage.scope_usage_bytes`), rate limits (5 per 15 minutes per IP and user), and scoped storage (`ctx.storage.put_scoped("bug_report", ...)`).
- Captures authenticated `user_id`, sanitized same-origin `Referer`, and `User-Agent`, records a `user_bug_report` incident, and ships with co-located tests.

## Per-route latency metrics and query-plan tests

`GET /_slabs/metrics` tracks request counts, 5xx counts, slow counts, and fixed-bucket `p50`, `p95`, and `p99` latency histograms per route mapped to `source_file` (Prometheus text by default, or JSON with `Accept: application/json`):

```bash
curl -H "Authorization: Bearer $SLABS_METRICS_TOKEN" \
     -H "Accept: application/json" \
     https://app.example.com/_slabs/metrics
```

Catch query regressions in co-located tests with `Db::explain_query_plan`:

```rust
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

    assert!(plan.iter().any(|line| line.contains("USING INDEX")), "got: {plan:?}");
    assert!(!plan.iter().any(|line| line.starts_with("SCAN ")), "unexpected scan: {plan:?}");
}
```

## Consume incidents via HTTP, webhooks, or the CLI

Four endpoints under `/_slabs/incidents` require `Authorization: Bearer $SLABS_METRICS_TOKEN` (returning `404` in `staging` and `production` when unset):

| Method | Path | Behavior |
| --- | --- | --- |
| `GET` | `/_slabs/incidents?status=active\|open\|reopened\|resolved\|all&limit=50` | List incidents ordered by `last_seen_at DESC`. |
| `GET` | `/_slabs/incidents/{id}` | Full metadata, `source_file`, `recent_occurrences_json`, attachment IDs, `repro_hint`, and `repro_test`. |
| `GET` | `/_slabs/incidents/{id}/attachments/{blob_id}` | Serve a scoped attachment with `BlobMeta::into_safe_response`. |
| `POST` | `/_slabs/incidents/{id}/resolve` | Mark `resolved` with optional `{"resolved_in_sha": "<sha>"}`. |

To forward state transitions (`incident.opened`, `incident.reopened`, `incident.resolved`) to Linear, Jira, GitHub Issues, or an agent trigger, set `SLABS_INCIDENT_WEBHOOK_URL` and `SLABS_INCIDENT_WEBHOOK_SECRET`. Slabs sends SSRF-validated `POST` requests with `X-Slabs-Protocol: slabs.incident.v1`, `X-Slabs-Event`, and `X-Slabs-Signature: sha256=<hex>`, keyed by deterministic `fingerprint`.

From the terminal (reading `SLABS_URL` and `SLABS_METRICS_TOKEN`, or `--url` and `--token`):

```bash
slabs incidents list --json
slabs incidents perf --json
slabs incidents show inc_01JXYZ...
slabs incidents resolve inc_01JXYZ... --sha 8a4f2c1
```

Pair these with `.agents/skills/fix-incident/SKILL.md` so an agent pulls an active incident, opens only `source_file` and `schema.sql`, completes `repro_test`, fixes the bug, runs `slabs check`, and resolves the incident.
