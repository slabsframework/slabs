// Unified Light/Dark theme toggle, Homepage link, Version Picker, and outdated-version banner.
(function () {
  var DEFAULT_VERSIONS = {
    latest: "v0.8.0",
    versions: ["v0.8.0", "v0.7.2", "v0.7.1", "v0.7.0", "v0.6.0"],
  };
  var HOMEPAGE_URL = "https://sogamoso.github.io/slabs-website/";
  var DOCS_SITE_PREFIX = "/slabs-docs";

  function getSavedTheme() {
    try {
      var v = localStorage.getItem("slabs-theme");
      if (v === "light" || v === "dark") return v;
    } catch (_) {}
    return null;
  }

  function getSystemTheme() {
    return window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches
      ? "dark"
      : "light";
  }

  function applyTheme(mode, persist) {
    var html = document.documentElement;
    var mdbookClass = mode === "dark" ? "coal" : "light";

    html.classList.remove("light", "rust", "coal", "navy", "ayu");
    html.classList.add(mdbookClass);
    html.setAttribute("data-theme", mode);

    var hlLight = document.getElementById("mdbook-highlight-css");
    var hlDark = document.getElementById("mdbook-tomorrow-night-css");
    var hlAyu = document.getElementById("mdbook-ayu-highlight-css");
    if (hlLight) hlLight.disabled = mode === "dark";
    if (hlDark) hlDark.disabled = mode !== "dark";
    if (hlAyu) hlAyu.disabled = true;

    var metaTheme = document.querySelector('meta[name="theme-color"]');
    if (metaTheme) {
      metaTheme.setAttribute("content", mode === "dark" ? "#121730" : "#ffffff");
    }

    if (persist) {
      try {
        localStorage.setItem("slabs-theme", mode);
        localStorage.setItem("mdbook-theme", mdbookClass);
      } catch (_) {}
    }

    var toggleBtn = document.getElementById("slabs-theme-toggle");
    if (toggleBtn) {
      var nextLabel = mode === "dark" ? "Switch to light theme" : "Switch to dark theme";
      toggleBtn.setAttribute("aria-label", nextLabel);
      toggleBtn.setAttribute("title", nextLabel);
      toggleBtn.setAttribute("aria-pressed", mode === "dark" ? "true" : "false");
    }
  }

  function detectLocation() {
    var path = window.location.pathname || "/";
    var basePrefix = "";
    var relPath = path;

    if (path === DOCS_SITE_PREFIX || path.indexOf(DOCS_SITE_PREFIX + "/") === 0) {
      basePrefix = DOCS_SITE_PREFIX;
      relPath = path.slice(DOCS_SITE_PREFIX.length) || "/";
    }

    var match = relPath.match(/^\/(v\d+\.\d+\.\d+(?:-[^/]+)?)(\/|$)/);
    return {
      basePrefix: basePrefix,
      currentVersion: match ? match[1] : null,
    };
  }

  function createThemeToggle() {
    var btn = document.createElement("button");
    btn.id = "slabs-theme-toggle";
    btn.className = "slabs-theme-toggle";
    btn.type = "button";
    btn.innerHTML =
      '<svg class="slabs-icon-sun" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' +
      '<circle cx="12" cy="12" r="4"></circle>' +
      '<path d="M12 2v2"></path><path d="M12 20v2"></path>' +
      '<path d="m4.93 4.93 1.41 1.41"></path><path d="m17.66 17.66 1.41 1.41"></path>' +
      '<path d="M2 12h2"></path><path d="M20 12h2"></path>' +
      '<path d="m6.34 17.66-1.41 1.41"></path><path d="m19.07 4.93-1.41 1.41"></path>' +
      "</svg>" +
      '<svg class="slabs-icon-moon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' +
      '<path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"></path>' +
      "</svg>";

    btn.addEventListener("click", function () {
      var current = document.documentElement.getAttribute("data-theme") || getSystemTheme();
      var next = current === "dark" ? "light" : "dark";
      applyTheme(next, true);
    });

    return btn;
  }

  function populateVersionSelect(select, data, loc) {
    var latest = data.latest || DEFAULT_VERSIONS.latest;
    var versions =
      Array.isArray(data.versions) && data.versions.length > 0
        ? data.versions
        : DEFAULT_VERSIONS.versions;

    select.innerHTML = "";
    versions.forEach(function (ver) {
      var opt = document.createElement("option");
      opt.value = ver;
      opt.textContent = ver === latest ? ver + " (latest)" : ver;
      select.appendChild(opt);
    });

    var active = loc.currentVersion || latest;
    if (versions.indexOf(active) !== -1) {
      select.value = active;
    } else {
      select.value = latest;
    }

    select.onchange = function () {
      var chosen = select.value;
      if (chosen === latest) {
        window.location.href = (loc.basePrefix || "") + "/";
      } else {
        window.location.href = (loc.basePrefix || "") + "/" + chosen + "/";
      }
    };

    renderOutdatedBanner(loc, latest);
  }

  function renderOutdatedBanner(loc, latest) {
    var existing = document.getElementById("slabs-version-banner");
    if (existing) existing.remove();

    if (!loc.currentVersion || loc.currentVersion === latest) return;

    var main = document.querySelector("#mdbook-content main") || document.querySelector("main");
    if (!main) return;

    var banner = document.createElement("div");
    banner.id = "slabs-version-banner";
    banner.className = "slabs-version-banner";
    banner.setAttribute("role", "note");

    var text = document.createTextNode(
      "You are reading documentation for Slabs " + loc.currentVersion + ". "
    );
    var link = document.createElement("a");
    link.href = (loc.basePrefix || "") + "/";
    link.textContent = "Switch to " + latest + " (latest).";

    banner.appendChild(text);
    banner.appendChild(link);
    main.insertBefore(banner, main.firstChild);
  }

  function init() {
    // Remove mdBook's multi-theme picker completely from the DOM.
    var oldToggle = document.getElementById("mdbook-theme-toggle");
    if (oldToggle) oldToggle.remove();
    var oldList = document.getElementById("mdbook-theme-list");
    if (oldList) oldList.remove();

    var rightButtons = document.querySelector(".menu-bar .right-buttons");
    if (rightButtons && !document.getElementById("slabs-topbar-controls")) {
      var controls = document.createElement("div");
      controls.id = "slabs-topbar-controls";
      controls.className = "slabs-topbar-controls";

      var homeLink = document.createElement("a");
      homeLink.className = "slabs-home-link";
      homeLink.href = HOMEPAGE_URL;
      homeLink.textContent = "Homepage";
      controls.appendChild(homeLink);

      var versionSelect = document.createElement("select");
      versionSelect.id = "slabs-version-select";
      versionSelect.className = "slabs-version-select";
      versionSelect.setAttribute("aria-label", "Documentation version");
      controls.appendChild(versionSelect);

      var themeToggle = createThemeToggle();
      controls.appendChild(themeToggle);

      rightButtons.insertBefore(controls, rightButtons.firstChild);

      var loc = detectLocation();
      populateVersionSelect(versionSelect, DEFAULT_VERSIONS, loc);

      var versionsUrl = (loc.basePrefix || "") + "/versions.json";
      if (typeof fetch === "function") {
        fetch(versionsUrl, { cache: "no-cache" })
          .then(function (res) {
            if (!res.ok) throw new Error("Failed to load versions.json");
            return res.json();
          })
          .then(function (data) {
            if (data && Array.isArray(data.versions)) {
              populateVersionSelect(versionSelect, data, loc);
            }
          })
          .catch(function () {});
      }
    }

    // Apply initial theme (explicit user choice or system preference).
    var initial = getSavedTheme() || getSystemTheme();
    applyTheme(initial, false);

    // Follow OS theme changes when no explicit override is saved.
    if (window.matchMedia) {
      var mq = window.matchMedia("(prefers-color-scheme: dark)");
      var onChange = function (e) {
        if (!getSavedTheme()) {
          applyTheme(e.matches ? "dark" : "light", false);
        }
      };
      if (typeof mq.addEventListener === "function") {
        mq.addEventListener("change", onChange);
      } else if (typeof mq.addListener === "function") {
        mq.addListener(onChange);
      }
    }
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
