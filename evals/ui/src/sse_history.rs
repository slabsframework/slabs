//! Exercise the bundled HTMX extension in real cached pages using the existing UI evaluator.
use super::*;

pub(super) const PAGE: &str = r#"<!doctype html>
<script defer src="/vendor/htmx.min.js"></script>
<script defer src="/vendor/htmx-ext-sse.js"></script>
<main hx-ext="sse">
  <section id="feed" sse-connect="/events?feed">
    <div id="items" sse-swap="item" hx-swap="beforeend"></div>
    <section id="updates" data-sse-connect="/events?updates">
      <div id="refresh" data-hx-trigger="sse:item" hx-post="/save"
           hx-vals='{"title":"refresh"}' hx-swap="beforeend"></div>
    </section>
  </section>
  <section id="finished" sse-connect="/events?finished" sse-close="item"></section>
</main>"#;

// Track source objects to catch leaks even when duplicate listeners render identical HTML.
const OBSERVE: &str = r"
const sources = [];
window.EventSource = class extends EventSource {
  constructor(...args) { super(...args); sources.push(this); }
};
const opened = {}, restored = {}, messages = {}, reprocessed = {};
const count = (counts, id) => { counts[id] = (counts[id] || 0) + 1; };
let fromCache = false;
let leaked = 0;
const active = () => sources.filter(s => s.readyState !== EventSource.CLOSED).length;
addEventListener('pageshow', e => { fromCache = e.persisted; });
// Register after the extension, so this observes cleanup before the page freezes.
addEventListener('load', () => addEventListener('pagehide', () => { leaked += active(); }));
document.addEventListener('htmx:afterProcessNode', e => {
  if (e.target.dataset.extra) count(reprocessed, e.target.id);
});
document.addEventListener('htmx:sseOpen', e => {
  count(opened, e.target.id);
  // Reprocess both nodes after subscription, before the first message can arrive.
  if (e.target.id === 'feed' && opened.feed === 1) {
    e.target.dataset.extra = 'changed';
    e.target.querySelector('#items').dataset.extra = 'changed';
    htmx.process(e.target);
  }
});
document.addEventListener('slabs:sse-restored', e => count(restored, e.target.id), true);
document.addEventListener('htmx:sseMessage', e => {
  const origin = new URL(e.detail.target.url).search;
  count(messages, e.target.id + origin);
});
window.snapshot = () => ({
  opened, restored, messages, reprocessed, fromCache, leaked, active: active(), created: sources.length,
  swaps: document.querySelectorAll('#items b').length,
  refreshes: document.querySelectorAll('#refresh b').length
});
";

#[test]
#[ignore = "requires Chrome with back/forward cache enabled"]
fn restores_live_subscriptions_once_per_history_visit() -> Result<(), String> {
    let rt = Runtime::new().map_err(|err| err.to_string())?;
    let root = repo_root()?;
    let pages = HashMap::from([
        ("live-item".into(), "<b>item</b>".into()),
        ("form-success".into(), "<b>refreshed</b>".into()),
    ]);
    let server = TestServer::start(&rt, &root, &root, pages)?;
    let mut browser = ChromeBrowser::launch(&rt, &chrome_binary()?)?;
    browser.call(
        "Page.addScriptToEvaluateOnNewDocument",
        json!({"source": OBSERVE}),
    )?;
    browser.navigate(&format!("{}history", server.url), 1024)?;

    // Both documents must come from the browser cache. A fresh GET would disguise a lost stream.
    for (action, page, visits) in [
        ("", "", 1),
        ("location.search = '?next'", "?next", 1),
        ("history.back()", "", 2),
        ("history.forward()", "?next", 2),
        ("history.back()", "", 3),
    ] {
        if !action.is_empty() {
            browser.js(action)?;
        }
        let ready = format!(
            "location.search === '{page}' && window.snapshot && snapshot().refreshes >= {visits}
             && snapshot().swaps >= {visits}
             && sources.some(s => s.url.endsWith('?finished') && s.readyState === EventSource.CLOSED)"
        );
        if !browser.wait(&ready, Duration::from_secs(5))? {
            return Err(format!(
                "SSE stalled after {action:?}: {}",
                browser.js("snapshot()")?
            ));
        }
        let restored = if visits == 1 {
            json!({})
        } else {
            json!({"feed": visits - 1, "updates": visits - 1})
        };
        assert_eq!(
            browser.js("snapshot()")?,
            json!({
                "opened": {"feed": visits, "updates": visits, "finished": 1},
                "created": 2 * visits + 1,
                "reprocessed": {"feed": 1, "items": 1},
                "active": 2,
                "leaked": 0,
                "restored": restored,
                "messages": {"items?feed": visits, "refresh?updates": visits},
                "swaps": visits,
                "refreshes": visits,
                "fromCache": visits > 1,
            }),
            "unexpected SSE lifecycle after {action}"
        );
    }

    // Keep creation, error and pagehide in one turn so neither the network nor a
    // retry can win a race against the test. Observe the actual timer cancellation.
    let cleanup = browser.js(
        r#"
        const main = document.querySelector('main');
        main.insertAdjacentHTML('beforeend', '<div sse-connect="/events?connecting"></div>');
        htmx.process(main.lastElementChild);
        const connecting = sources.at(-1);
        const retrying = sources.find(s => s.url.endsWith('?feed') && s.readyState === EventSource.OPEN);
        retrying.close();
        const schedule = window.setTimeout, cancel = window.clearTimeout;
        const timers = new Set();
        window.setTimeout = (...args) => {
          const id = schedule(...args);
          timers.add(id);
          return id;
        };
        window.clearTimeout = id => { timers.delete(id); cancel(id); };
        retrying.dispatchEvent(new Event('error'));
        const queued = timers.size;
        const wasConnecting = connecting.readyState === EventSource.CONNECTING;
        dispatchEvent(new PageTransitionEvent('pagehide', {persisted: true}));
        ({wasConnecting, queued, pending: timers.size, active: active()})
        "#,
    )?;
    assert_eq!(
        cleanup,
        json!({"wasConnecting": true, "queued": 1, "pending": 0, "active": 0})
    );
    Ok(())
}
