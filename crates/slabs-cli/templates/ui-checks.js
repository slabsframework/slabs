// Browser-only helpers for targeted UI tests. No build step or Node runtime.
// These are observable checks, not a complete accessibility audit.

function visible(element) {
  const style = element.ownerDocument.defaultView.getComputedStyle(element);
  return element.getClientRects().length > 0 &&
    style.visibility !== "hidden" && style.visibility !== "collapse";
}

function referenceText(element, attribute) {
  return (element.getAttribute(attribute) || "").trim().split(/\s+/)
    .filter(Boolean)
    .map((id) => element.ownerDocument.getElementById(id)?.textContent?.trim() || "")
    .filter(Boolean).join(" ");
}

function dialogName(element) {
  return referenceText(element, "aria-labelledby") ||
    element.getAttribute("aria-label")?.trim() ||
    element.getAttribute("title")?.trim() || "";
}

/** Check only visible dialogs and explicitly declared invalid-field error references. */
export function auditDocument(doc = document) {
  const unnamed = [...doc.querySelectorAll("dialog[open], [role='dialog'], [role='alertdialog']")]
    .filter(visible).filter((element) => !dialogName(element))
    .map((element) => element.id || element.tagName.toLowerCase());
  const invalidReferences = [...doc.querySelectorAll("[aria-invalid='true'][aria-errormessage]")]
    .filter(visible).filter((element) => {
      const ids = (element.getAttribute("aria-errormessage") || "").trim().split(/\s+/).filter(Boolean);
      return ids.length === 0 || ids.some((id) => {
        const error = doc.getElementById(id);
        return !error || !error.textContent?.trim() || !visible(error);
      });
    }).map((element) => element.id || element.getAttribute("name") || element.tagName.toLowerCase());
  return [
    { name: "visibleDialogsNamed", pass: unnamed.length === 0, detail: unnamed },
    { name: "declaredErrorReferencesResolve", pass: invalidReferences.length === 0, detail: invalidReferences },
  ];
}

/** Inspect after a real keyboard action; synthetic KeyboardEvents do not invoke browser defaults. */
export function dialogState(selector, doc = document) {
  const dialog = doc.querySelector(selector);
  if (!dialog) throw new Error(`Dialog missing: ${selector}`);
  return {
    open: dialog.tagName === "DIALOG" ? dialog.open : visible(dialog),
    named: Boolean(dialogName(dialog)),
    focusInside: dialog.contains(doc.activeElement),
    activeId: doc.activeElement?.id || "",
  };
}

/** Inspect an explicitly invalid field; compare errorText with the expected server message. */
export function associatedErrorState(selector, doc = document) {
  const input = doc.querySelector(selector);
  if (!input) throw new Error(`Input missing: ${selector}`);
  const attributes = ["aria-errormessage", "aria-describedby"];
  const ids = attributes.flatMap((attribute) =>
    (input.getAttribute(attribute) || "").trim().split(/\s+/).filter(Boolean));
  const missingIds = ids.filter((id) => !doc.getElementById(id));
  const errorText = attributes.map((attribute) => referenceText(input, attribute))
    .filter(Boolean).join(" ");
  const nativeError = input.validationMessage || "";
  return {
    invalid: input.getAttribute("aria-invalid") === "true" || input.matches(":invalid"),
    associated: missingIds.length === 0 && Boolean(errorText || nativeError),
    errorText: errorText || nativeError,
    missingIds,
  };
}

/** Recheck at narrow viewports and enlarged text; table-local scrolling is allowed. */
export function layoutState(doc = document) {
  const overflowPx = Math.max(0, doc.documentElement.scrollWidth - doc.defaultView.innerWidth);
  return { fitsViewport: overflowPx <= 2, overflowPx };
}

/** Target only decorative motion that the recipe promises to disable under reduced motion. */
export function motionState(selectors, doc = document) {
  const win = doc.defaultView;
  const reducedMotion = win.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const offenders = [];
  for (const selector of selectors) {
    for (const element of doc.querySelectorAll(selector)) {
      const style = win.getComputedStyle(element);
      const durations = `${style.animationDuration},${style.transitionDuration}`.split(",");
      if (reducedMotion && visible(element) && durations.some((value) => parseFloat(value) > 0)) {
        offenders.push(element.id || selector);
      }
    }
  }
  return { reducedMotion, offenders };
}
