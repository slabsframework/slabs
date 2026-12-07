// Delegation continues working when HTMX or another fragment renderer replaces a trigger.
let dialogTrigger = null;
document.addEventListener('click', event => {
  if (event.target.closest('#open-dialog')) {
    dialogTrigger = event.target.closest('#open-dialog');
    document.querySelector('#confirm-dialog').showModal();
  }
});
document.querySelector('#confirm-dialog')?.addEventListener('close', () => {
  if (dialogTrigger?.isConnected) dialogTrigger.focus();
  else document.querySelector('#open-dialog')?.focus();
});
document.addEventListener('submit', async event => {
  const form = event.target;
  if (!form.matches('#item-form')) return;
  event.preventDefault();
  const response = await fetch(form.action, {
    method: 'POST', body: new URLSearchParams(new FormData(form)),
  });
  if (response.ok || response.status === 422) {
    // This is trusted, same-origin server-rendered Maud HTML, not user HTML.
    document.querySelector('#form-region').innerHTML = await response.text();
    if (response.status === 422) document.querySelector('#title')?.focus();
  }
});
const toggle = document.querySelector('#nav-toggle');
const nav = document.querySelector('#site-nav');
if (toggle && nav) {
  const desktop = matchMedia('(min-width: 48rem)');
  const setExpanded = expanded => {
    toggle.setAttribute('aria-expanded', String(expanded));
    nav.hidden = !expanded;
  };
  const layout = () => {
    toggle.hidden = desktop.matches;
    setExpanded(desktop.matches);
  };
  toggle.addEventListener('click', () => setExpanded(toggle.getAttribute('aria-expanded') !== 'true'));
  document.addEventListener('keydown', event => {
    if (event.key === 'Escape' && !desktop.matches && toggle.getAttribute('aria-expanded') === 'true') {
      setExpanded(false);
      toggle.focus();
    }
  });
  desktop.addEventListener('change', layout);
  layout();
}
if (document.querySelector('#items')) {
  const events = new EventSource('/events');
  events.addEventListener('item', event => {
    const fragment = document.createElement('template');
    fragment.innerHTML = event.data;
    const item = fragment.content.querySelector('li[id]');
    if (item && !document.getElementById(item.id)) {
      document.querySelector('#items').append(item);
      document.querySelector('#updates-status').textContent = 'One new item added.';
    }
  });
  addEventListener('pagehide', () => events.close(), { once: true });
}
