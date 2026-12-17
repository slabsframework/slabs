(function () {
  "use strict";

  var STORAGE_KEY = "slabs-theme";
  var mediaQuery = window.matchMedia("(prefers-color-scheme: dark)");

  function getSavedPreference() {
    try {
      var val = localStorage.getItem(STORAGE_KEY);
      return val === "dark" || val === "light" || val === "system" ? val : "system";
    } catch (_) {
      return "system";
    }
  }

  function getSystemTheme() {
    return mediaQuery.matches ? "dark" : "light";
  }

  function nextPreference(currentPref) {
    var order =
      getSystemTheme() === "dark"
        ? ["system", "light", "dark"]
        : ["system", "dark", "light"];
    var idx = order.indexOf(currentPref);
    return order[(idx + 1) % order.length];
  }

  function applyTheme(pref, persist) {
    var resolved = pref === "system" ? getSystemTheme() : pref;
    document.documentElement.setAttribute("data-theme-pref", pref);
    document.documentElement.setAttribute("data-theme", resolved);
    document.documentElement.style.colorScheme = resolved;

    if (persist) {
      try {
        localStorage.setItem(STORAGE_KEY, pref);
      } catch (_) {}
    }

    var toggle = document.getElementById("theme-toggle");
    if (toggle) {
      var next = nextPreference(pref);
      var labels = {
        system: "Theme: System (click to switch to " + next + ")",
        light: "Theme: Light (click to switch to " + next + ")",
        dark: "Theme: Dark (click to switch to " + next + ")",
      };
      var label = labels[pref] || labels.system;
      toggle.setAttribute("data-theme-pref", pref);
      toggle.setAttribute("aria-label", label);
      toggle.setAttribute("title", label);
    }
  }

  function initThemeToggle() {
    var currentPref = getSavedPreference();
    applyTheme(currentPref, false);

    var toggle = document.getElementById("theme-toggle");
    if (toggle) {
      toggle.addEventListener("click", function () {
        var pref =
          document.documentElement.getAttribute("data-theme-pref") || getSavedPreference();
        var next = nextPreference(pref);
        applyTheme(next, true);
      });
    }

    var onSystemChange = function () {
      if (getSavedPreference() === "system") {
        applyTheme("system", false);
      }
    };

    if (typeof mediaQuery.addEventListener === "function") {
      mediaQuery.addEventListener("change", onSystemChange);
    } else if (typeof mediaQuery.addListener === "function") {
      mediaQuery.addListener(onSystemChange);
    }
  }

  function initCodeTabs() {
    var tablist = document.querySelector('[role="tablist"]');
    if (!tablist) return;

    var workbench = tablist.closest(".code-workbench");
    var header = document.querySelector(".site-header");
    var tabs = Array.prototype.slice.call(tablist.querySelectorAll('[role="tab"]'));
    var panels = tabs.map(function (tab) {
      return document.getElementById(tab.getAttribute("aria-controls"));
    });

    function selectTab(index, moveFocus) {
      // A shorter file can otherwise leave the toolbar above the viewport.
      if (panels[index] && panels[index].hidden && workbench && header &&
          workbench.getBoundingClientRect().top < header.getBoundingClientRect().bottom) {
        workbench.scrollIntoView({ block: "start", behavior: "instant" });
      }
      tabs.forEach(function (tab, i) {
        var selected = i === index;
        tab.setAttribute("aria-selected", String(selected));
        tab.setAttribute("tabindex", selected ? "0" : "-1");
        if (panels[i]) {
          panels[i].hidden = !selected;
        }
      });
      if (moveFocus) {
        tabs[index].focus();
      }
    }

    tabs.forEach(function (tab, index) {
      tab.addEventListener("click", function () {
        selectTab(index, false);
      });

      tab.addEventListener("keydown", function (event) {
        var nextIndex = null;
        if (event.key === "ArrowRight") {
          nextIndex = (index + 1) % tabs.length;
        } else if (event.key === "ArrowLeft") {
          nextIndex = (index - 1 + tabs.length) % tabs.length;
        } else if (event.key === "Home") {
          nextIndex = 0;
        } else if (event.key === "End") {
          nextIndex = tabs.length - 1;
        }

        if (nextIndex !== null) {
          event.preventDefault();
          selectTab(nextIndex, true);
        }
      });
    });
  }

  function copyText(text, button) {
    var label = button.querySelector(".copy-label");
    var original = label ? label.textContent : "Copy";

    function markCopied() {
      button.setAttribute("data-copied", "true");
      if (label) label.textContent = "Copied";
      var status = document.getElementById("copy-status");
      if (status) {
        status.textContent = "Copied to clipboard.";
      }
      window.setTimeout(function () {
        button.removeAttribute("data-copied");
        if (label) label.textContent = original;
        if (status) status.textContent = "";
      }, 1800);
    }

    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      navigator.clipboard.writeText(text).then(markCopied).catch(function () {
        fallbackCopy(text, markCopied);
      });
    } else {
      fallbackCopy(text, markCopied);
    }
  }

  function fallbackCopy(text, onSuccess) {
    var area = document.createElement("textarea");
    area.value = text;
    area.setAttribute("readonly", "");
    area.style.position = "fixed";
    area.style.opacity = "0";
    document.body.appendChild(area);
    area.select();
    try {
      document.execCommand("copy");
      onSuccess();
    } catch (_) {}
    document.body.removeChild(area);
  }

  function initCopyButtons() {
    var buttons = document.querySelectorAll("[data-copy-text], [data-copy-active-panel]");
    Array.prototype.forEach.call(buttons, function (button) {
      button.addEventListener("click", function () {
        var literal = button.getAttribute("data-copy-text");
        if (literal !== null) {
          copyText(literal, button);
          return;
        }

        var activePanel = document.querySelector(".code-panel:not([hidden]) pre code");
        if (activePanel) {
          copyText(activePanel.textContent.trim(), button);
        }
      });
    });
  }

  function init() {
    initThemeToggle();
    initCodeTabs();
    initCopyButtons();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
