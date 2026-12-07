// Bombadil UI property-based testing specification for this Slabs app.
//
// Zero Node.js runtime required: run with `slabs verify ui`.

import { always } from "@antithesishq/bombadil";
import { actions, extract } from "@antithesishq/bombadil/browser";

export {
  back,
  clicks,
  forward,
  inputs,
  reload,
  scroll,
  waitOnce,
} from "@antithesishq/bombadil/browser/defaults/actions";

// The default `reload` and `waitOnce` both pass after a `Wait`, so a page with
// nothing to click or scroll and no history to go back to, like the starter
// home page, leaves Bombadil with no action and the run fails. Offering a
// reload after a wait keeps exploring such a page until the time limit.
const lastAction = extract((state) => state.lastAction);

export const reloadAfterWait = actions(() =>
  lastAction.current === "Wait" ? ["Reload"] : [],
);

export {
  noConsoleErrors,
  noHttpErrorCodes,
  noUncaughtExceptions,
} from "@antithesishq/bombadil/browser/defaults/properties";

// Enforce zero unhandled promise rejections from application or library code,
// excluding Chromium's stackless `:0:0` engine-internal cross-document
// `@view-transition` abort in headless browsers.
const appUnhandledPromiseRejections = extract((state) =>
  state.errors.uncaughtExceptions
    .filter((e) => {
      if (!(e.text || "").startsWith("Uncaught (in promise)")) return false;
      const detail = String(
        e.remote_object?.description ?? e.remote_object?.value ?? e.text ?? "",
      );
      const isBrowserViewTransitionAbort =
        e.line === 0 &&
        e.column === 0 &&
        (!e.stacktrace || e.stacktrace.length === 0) &&
        detail.includes("ViewTransition opt-in disabled");
      return !isBrowserViewTransitionAbort;
    })
    .map((e) =>
      `${e.text ?? ""} ${e.remote_object?.description ?? e.remote_object?.value ?? ""}`.trim(),
    ),
);

export const noUnhandledPromiseRejections = always(
  () => appUnhandledPromiseRejections.current.length === 0,
);

const SERVER_ERROR_PATTERNS = [
  "internal server error",
  "500 internal",
  "something went wrong on our side",
  "panicked at",
  "rust_backtrace",
  "application error",
  "service unavailable",
];

const pageSnapshot = extract((state) => {
  const doc = state.document;
  const win = state.window;
  const html = doc.documentElement;
  const body = doc.body;
  const visibleText = body ? body.innerText || "" : "";
  const main = doc.querySelector("main");
  const mainRect = main ? main.getBoundingClientRect() : null;
  const mainText = main ? (main as HTMLElement).innerText || "" : "";

  return {
    pathname: win.location.pathname || "/",
    title: doc.title || "",
    dataTheme: html ? html.getAttribute("data-theme") : null,
    hasDarkClass: html ? html.classList.contains("dark") : false,
    visibleText,
    scrollWidth: html ? html.scrollWidth : 0,
    innerWidth: win.innerWidth || 0,
    hasMain: Boolean(main),
    mainVisible: Boolean(mainRect && mainRect.width > 0 && mainRect.height > 0),
    mainTextLength: mainText.trim().length,
  };
});

export const noServerErrorPages = always(() => {
  const s = pageSnapshot.current;
  const lowerBody = s.visibleText.toLowerCase();
  const lowerTitle = s.title.toLowerCase();
  return !SERVER_ERROR_PATTERNS.some(
    (pat) => lowerBody.includes(pat) || lowerTitle.includes(pat),
  );
});

export const nonEmptyDocumentTitle = always(() => {
  return pageSnapshot.current.title.trim().length > 0;
});

export const mainContentVisible = always(() => {
  const s = pageSnapshot.current;
  if (!s.hasMain) return true;
  return s.mainVisible && s.mainTextLength > 0;
});

export const noHorizontalOverflow = always(() => {
  const s = pageSnapshot.current;
  if (s.innerWidth <= 0) return true;
  return s.scrollWidth <= s.innerWidth + 2;
});

export const noRawJsonLeakedIntoDom = always(() => {
  const text = pageSnapshot.current.visibleText;
  return !/\{"[a-z_]+":/.test(text);
});

export const validThemeState = always(() => {
  const s = pageSnapshot.current;
  if (s.dataTheme === "dark") return s.hasDarkClass;
  if (s.dataTheme === "light") return !s.hasDarkClass;
  return true;
});

// Keep checks inside extract: its callback runs in the page, not the spec runtime.
// These checks deliberately do not require custom errors for every invalid input:
// native constraint validation and aria-describedby are also valid patterns.
const accessibilitySnapshot = extract((state) => {
  const doc = state.document;
  const visible = (element: Element) => {
    const style = state.window.getComputedStyle(element);
    return element.getClientRects().length > 0 &&
      style.visibility !== "hidden" && style.visibility !== "collapse";
  };
  const named = (element: Element) => {
    const ids = (element.getAttribute("aria-labelledby") || "").trim().split(/\s+/).filter(Boolean);
    return ids.some((id) => Boolean(doc.getElementById(id)?.textContent?.trim())) ||
      Boolean(element.getAttribute("aria-label")?.trim() || element.getAttribute("title")?.trim());
  };
  return {
    unnamedDialogs: [...doc.querySelectorAll("dialog[open], [role='dialog'], [role='alertdialog']")]
      .filter(visible).filter((element) => !named(element))
      .map((element) => element.id || element.tagName.toLowerCase()),
    brokenErrorReferences: [...doc.querySelectorAll("[aria-invalid='true'][aria-errormessage]")]
      .filter(visible).filter((element) => {
        const ids = (element.getAttribute("aria-errormessage") || "").trim().split(/\s+/).filter(Boolean);
        return ids.length === 0 || ids.some((id) => {
          const error = doc.getElementById(id);
          return !error || !error.textContent?.trim() || !visible(error);
        });
      }).map((element) => element.id || element.getAttribute("name") || element.tagName.toLowerCase()),
  };
});

export const visibleDialogsNamed = always(
  () => accessibilitySnapshot.current.unnamedDialogs.length === 0,
);

export const declaredErrorReferencesResolve = always(
  () => accessibilitySnapshot.current.brokenErrorReferences.length === 0,
);

// --- App-specific invariants & targeted action generators ---
// Add domain-specific LTL properties below (for example: unauthenticated pages
// never render admin links or secrets, key dialogs open cleanly, and interactive
// controls keep their expected state across HTMX swaps and history navigation).
