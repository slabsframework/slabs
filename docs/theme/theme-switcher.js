// Unified Light/Dark theme toggle, responsive Slabs logo, versioned GitHub source link,
// Version Picker, Phoenix-style bottom prev/next cards, and page footer.
(function () {
  var DEFAULT_VERSIONS = {
    latest: "v0.22.1",
    versions: ["main", "v0.22.1", "v0.22.0", "v0.21.5", "v0.21.4", "v0.21.3", "v0.21.2", "v0.21.1", "v0.21.0", "v0.20.0", "v0.19.0", "v0.18.1", "v0.18.0", "v0.17.0", "v0.16.1", "v0.16.0", "v0.15.6", "v0.15.5", "v0.15.4", "v0.15.3", "v0.15.2", "v0.15.1", "v0.15.0", "v0.14.1", "v0.14.0", "v0.13.0", "v0.12.0", "v0.11.0", "v0.10.0", "v0.9.0", "v0.8.0", "v0.7.2", "v0.7.1", "v0.7.0", "v0.6.0"],
  };
  var HOMEPAGE_URL = "https://slabsframework.github.io/slabs/";
  var DOCS_REPO_URL = "https://github.com/slabsframework/slabs";
  var CRATE_URL = "https://crates.io/crates/slabs-framework";
  var API_DOCS_BASE_URL = "https://docs.rs/slabs-framework";
  var MDBOOK_VERSION = "v0.5.4";
  var DOCS_SITE_PREFIX = "/slabs/docs";
  var LEGACY_DOCS_TAGS = {
    "v0.6.0": true,
    "v0.7.0": true,
    "v0.7.1": true,
    "v0.7.2": true,
    "v0.8.0": true,
    "v0.9.0": true,
    "v0.10.0": true,
    "v0.11.0": true,
    "v0.12.0": true,
    "v0.13.0": true,
    "v0.14.0": true,
    "v0.14.1": true,
  };

  function getSavedPreference() {
    try {
      var v = localStorage.getItem("slabs-theme");
      if (v === "light" || v === "dark" || v === "system") return v;
    } catch (_) {}
    return "system";
  }

  function getSystemTheme() {
    return window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches
      ? "dark"
      : "light";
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
    var html = document.documentElement;
    var mode = pref === "system" ? getSystemTheme() : pref;
    var mdbookClass = mode === "dark" ? "coal" : "light";

    html.classList.remove("light", "rust", "coal", "navy", "ayu");
    html.classList.add(mdbookClass);
    html.setAttribute("data-theme", mode);
    html.setAttribute("data-theme-pref", pref);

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
        localStorage.setItem("slabs-theme", pref);
        localStorage.setItem("mdbook-theme", mdbookClass);
      } catch (_) {}
    }

    var toggleBtn = document.getElementById("slabs-theme-toggle");
    if (toggleBtn) {
      var next = nextPreference(pref);
      var labels = {
        system: "Theme: System (click to switch to " + next + ")",
        light: "Theme: Light (click to switch to " + next + ")",
        dark: "Theme: Dark (click to switch to " + next + ")",
      };
      var label = labels[pref] || labels.system;
      toggleBtn.setAttribute("aria-label", label);
      toggleBtn.setAttribute("title", label);
      toggleBtn.setAttribute("data-theme-pref", pref);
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

    var match = relPath.match(/^\/(main|v\d+\.\d+\.\d+(?:-[^/]+)?)(\/.*|$)/);
    var currentVersion = match ? match[1] : null;
    var pagePath = match ? match[2] || "/" : relPath;
    var versionRoot = (basePrefix || "") + (currentVersion ? "/" + currentVersion : "");

    return {
      basePrefix: basePrefix,
      currentVersion: currentVersion,
      versionRoot: versionRoot,
      pagePath: pagePath,
    };
  }

  function resolveDocRelativePath(pagePath) {
    var clean = (pagePath || "/").split("?")[0].split("#")[0];
    if (clean === "/" || clean === "" || clean === "/index.html" || clean === "/print.html") {
      return "introduction.md";
    }
    clean = clean.replace(/^\/+/, "");
    if (clean.slice(-5) === ".html") {
      clean = clean.slice(0, -5) + ".md";
    }
    return clean;
  }

  function resolveDocSourceTarget(pagePath, tag) {
    var rel = resolveDocRelativePath(pagePath);
    if (LEGACY_DOCS_TAGS[tag]) {
      return { gitRef: "docs-" + tag, docPath: "docs/" + rel };
    }
    if (tag === "v0.15.0") {
      return { gitRef: "docs-v0.15.0", docPath: "docs/src/" + rel };
    }
    return { gitRef: tag, docPath: "docs/src/" + rel };
  }

  function resolveApiDocsUrl(loc, latest) {
    var ver = loc.currentVersion || latest || DEFAULT_VERSIONS.latest;
    if (!ver || ver === "main") {
      return API_DOCS_BASE_URL + "/latest/slabs/";
    }
    return API_DOCS_BASE_URL + "/" + ver.replace(/^v/, "") + "/slabs/";
  }

  function updateApiDocsLink(loc, latest) {
    var apiLink = document.getElementById("slabs-api-docs-link");
    if (apiLink) {
      apiLink.href = resolveApiDocsUrl(loc, latest);
    }
  }

  function updateGithubSourceLink(loc, latest) {
    var gitEl =
      document.getElementById("git-repository-button") ||
      document.querySelector('.right-buttons a[href*="github.com/slabsframework/slabs"]');
    var gitBtn = gitEl ? gitEl.closest("a") || gitEl : null;
    if (!gitBtn) return;

    var tag = loc.currentVersion || latest || DEFAULT_VERSIONS.latest;
    var target = resolveDocSourceTarget(loc.pagePath, tag);
    gitBtn.href = DOCS_REPO_URL + "/blob/" + target.gitRef + "/" + target.docPath;
    gitBtn.setAttribute("title", "View source on GitHub (" + tag + ": " + target.docPath + ")");
    gitBtn.setAttribute("aria-label", "View source on GitHub (" + tag + ": " + target.docPath + ")");
  }

  function mountBrandLogo(loc) {
    var leftButtons = document.querySelector(".menu-bar .left-buttons");
    if (!leftButtons || document.getElementById("slabs-brand-link")) return;

    var link = document.createElement("a");
    link.id = "slabs-brand-link";
    link.className = "slabs-brand-link";
    link.href = HOMEPAGE_URL;
    link.setAttribute("aria-label", "Slabs homepage");
    link.setAttribute("title", "Slabs homepage");

    var assetBase = (loc.versionRoot || "") + "/assets/";

    var fullLogo = document.createElement("img");
    fullLogo.className = "slabs-brand-full";
    fullLogo.src = assetBase + "slabs-logo.svg";
    fullLogo.alt = "Slabs";
    fullLogo.height = 22;

    var markLogo = document.createElement("img");
    markLogo.className = "slabs-brand-mark";
    markLogo.src = assetBase + "slabs-mark.svg";
    markLogo.alt = "Slabs";
    markLogo.height = 22;

    link.appendChild(fullLogo);
    link.appendChild(markLogo);

    var sidebarToggle = document.getElementById("mdbook-sidebar-toggle");
    if (sidebarToggle && sidebarToggle.parentNode === leftButtons) {
      leftButtons.insertBefore(link, sidebarToggle.nextSibling);
    } else {
      leftButtons.appendChild(link);
    }
  }

  function createThemeToggle() {
    var btn = document.createElement("button");
    btn.id = "slabs-theme-toggle";
    btn.className = "slabs-theme-toggle";
    btn.type = "button";
    btn.innerHTML =
      '<svg class="slabs-icon-system" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' +
      '<rect x="2" y="3" width="20" height="14" rx="2.5"></rect>' +
      '<line x1="2.5" y1="13.5" x2="21.5" y2="13.5"></line>' +
      '<path d="M9.5 17L8 21h8l-1.5-4"></path>' +
      "</svg>" +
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
      var currentPref = document.documentElement.getAttribute("data-theme-pref") || getSavedPreference();
      var next = nextPreference(currentPref);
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
    select.value = versions.indexOf(active) !== -1 ? active : latest;

    select.onchange = function () {
      var chosen = select.value;
      if (chosen === latest) {
        window.location.href = (loc.basePrefix || "") + "/";
      } else {
        window.location.href = (loc.basePrefix || "") + "/" + chosen + "/";
      }
    };

    updateGithubSourceLink(loc, latest);
    updateApiDocsLink(loc, latest);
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

    var msg =
      loc.currentVersion === "main"
        ? "You are reading unreleased documentation from main. "
        : "You are reading documentation for Slabs " + loc.currentVersion + ". ";
    var text = document.createTextNode(msg);
    var link = document.createElement("a");
    link.href = (loc.basePrefix || "") + "/";
    link.textContent = "Switch to " + latest + " (latest).";

    banner.appendChild(text);
    banner.appendChild(link);
    main.insertBefore(banner, main.firstChild);
  }

  function lookupChapterTitle(href) {
    if (!href) return "";
    var targetUrl;
    try {
      targetUrl = new URL(href, window.location.href);
    } catch (_) {
      return "";
    }

    var sidebarLinks = document.querySelectorAll("#mdbook-sidebar ol.chapter a, .sidebar ol.chapter a");
    for (var i = 0; i < sidebarLinks.length; i++) {
      var a = sidebarLinks[i];
      try {
        var linkUrl = new URL(a.getAttribute("href"), window.location.href);
        if (linkUrl.pathname === targetUrl.pathname) {
          var clone = a.cloneNode(true);
          var nums = clone.querySelectorAll("strong[aria-hidden='true']");
          for (var j = 0; j < nums.length; j++) {
            nums[j].remove();
          }
          var txt = (clone.textContent || "").replace(/\s+/g, " ").trim();
          if (txt) return txt;
        }
      } catch (_) {}
    }

    var stem = targetUrl.pathname
      .split("/")
      .pop()
      .replace(/\.html$/, "")
      .replace(/[-_]+/g, " ");
    return stem ? stem.charAt(0).toUpperCase() + stem.slice(1) : "Documentation";
  }

  function renderPageNavAndFooter(loc) {
    if (loc.pagePath === "/print.html") return;

    var main = document.querySelector("#mdbook-content main") || document.querySelector("main");
    if (!main) return;

    if (!document.getElementById("slabs-page-nav")) {
      var prevEl = document.querySelector("a.nav-chapters.previous");
      var nextEl = document.querySelector("a.nav-chapters.next");

      if (prevEl || nextEl) {
        var nav = document.createElement("nav");
        nav.id = "slabs-page-nav";
        nav.className = "slabs-page-nav";
        nav.setAttribute("aria-label", "Page navigation");

        if (prevEl) {
          var prevHref = prevEl.getAttribute("href");
          var prevCard = document.createElement("a");
          prevCard.className = "slabs-page-nav-card slabs-page-nav-prev";
          prevCard.href = prevHref;
          prevCard.setAttribute("rel", "prev");

          var prevDir = document.createElement("span");
          prevDir.className = "slabs-page-nav-dir";
          prevDir.textContent = "\u2190 Previous Page";

          var prevTitle = document.createElement("span");
          prevTitle.className = "slabs-page-nav-title";
          prevTitle.textContent = lookupChapterTitle(prevHref);

          prevCard.appendChild(prevDir);
          prevCard.appendChild(prevTitle);
          nav.appendChild(prevCard);
        } else {
          var spacer = document.createElement("div");
          spacer.className = "slabs-page-nav-spacer";
          spacer.setAttribute("aria-hidden", "true");
          nav.appendChild(spacer);
        }

        if (nextEl) {
          var nextHref = nextEl.getAttribute("href");
          var nextCard = document.createElement("a");
          nextCard.className = "slabs-page-nav-card slabs-page-nav-next";
          nextCard.href = nextHref;
          nextCard.setAttribute("rel", "next");

          var nextDir = document.createElement("span");
          nextDir.className = "slabs-page-nav-dir";
          nextDir.textContent = "Next Page \u2192";

          var nextTitle = document.createElement("span");
          nextTitle.className = "slabs-page-nav-title";
          nextTitle.textContent = lookupChapterTitle(nextHref);

          nextCard.appendChild(nextDir);
          nextCard.appendChild(nextTitle);
          nav.appendChild(nextCard);
        }

        main.appendChild(nav);
      }
    }

    if (!document.getElementById("slabs-doc-footer")) {
      var footer = document.createElement("footer");
      footer.id = "slabs-doc-footer";
      footer.className = "slabs-doc-footer";

      var linksRow = document.createElement("p");
      linksRow.className = "slabs-doc-footer-links";

      var pageRawPath = resolveDocRelativePath(loc.pagePath);
      var pageLlmsHref = (loc.versionRoot || "") + "/raw/" + pageRawPath;
      var fullLlmsHref = (loc.versionRoot || "") + "/llms-full.txt";
      var pdfHref = (loc.versionRoot || "") + "/slabs-docs.pdf";

      var items = [
        { text: "Crates.io", href: CRATE_URL },
        { id: "slabs-api-docs-link", text: "API Docs", href: resolveApiDocsUrl(loc, DEFAULT_VERSIONS.latest) },
        { text: "View this page's llms.txt", href: pageLlmsHref },
        { text: "View llms-full.txt", href: fullLlmsHref },
        { text: "Download PDF version", href: pdfHref },
      ];

      items.forEach(function (item) {
        var a = document.createElement("a");
        if (item.id) a.id = item.id;
        a.href = item.href;
        a.textContent = item.text;
        a.target = "_blank";
        a.rel = "noopener noreferrer";
        linksRow.appendChild(a);
      });

      var metaRow = document.createElement("p");
      metaRow.className = "slabs-doc-footer-meta";
      metaRow.appendChild(document.createTextNode("Built using "));

      var mdbookLink = document.createElement("a");
      mdbookLink.href = "https://rust-lang.github.io/mdBook/";
      mdbookLink.textContent = "mdBook";
      mdbookLink.target = "_blank";
      mdbookLink.rel = "noopener noreferrer";
      metaRow.appendChild(mdbookLink);

      metaRow.appendChild(document.createTextNode(" (" + MDBOOK_VERSION + ")"));

      footer.appendChild(linksRow);
      footer.appendChild(metaRow);
      main.appendChild(footer);
    }
  }

  function setupCollapsibleSidebar() {
    var chapterList =
      document.querySelector("#mdbook-sidebar ol.chapter") ||
      document.querySelector(".sidebar ol.chapter");
    if (!chapterList || chapterList.getAttribute("data-slabs-collapsible") === "true") {
      return;
    }

    var children = Array.prototype.slice.call(chapterList.children);
    var leadingItems = [];
    var groups = [];
    var currentGroup = null;

    for (var i = 0; i < children.length; i++) {
      var el = children[i];
      if (el.classList.contains("part-title")) {
        currentGroup = {
          partLi: el,
          title: (el.textContent || "").trim(),
          items: [],
        };
        groups.push(currentGroup);
      } else if (el.tagName === "LI") {
        // mdBook emits an empty <li class="chapter-item"> before each <li class="part-title">.
        var isEmpty = !el.querySelector("a") && !(el.textContent || "").trim();
        if (isEmpty) {
          el.remove();
          continue;
        }
        if (currentGroup) {
          currentGroup.items.push(el);
        } else {
          leadingItems.push(el);
        }
      }
    }

    if (leadingItems.length > 0) {
      if (groups.length > 0 && groups[0].title === "Getting Started") {
        groups[0].items = leadingItems.concat(groups[0].items);
      } else {
        var firstLink = leadingItems[0].querySelector(".chapter-link-wrapper > a, a");
        var leadingTitle = firstLink ? (firstLink.textContent || "").trim() : "Introduction";
        groups.unshift({
          partLi: null,
          title: leadingTitle || "Introduction",
          items: leadingItems,
        });
      }
    }

    if (groups.length === 0) return;

    var anyActiveGroup = false;
    var sectionEntries = groups.map(function (group, idx) {
      var hasActive = group.items.some(function (item) {
        return !!item.querySelector("a.active");
      });
      if (hasActive) anyActiveGroup = true;
      return { group: group, idx: idx, hasActive: hasActive };
    });

    function setSectionOpen(sectionLi, toggleBtn, listEl, isOpen) {
      sectionLi.classList.toggle("is-open", isOpen);
      toggleBtn.setAttribute("aria-expanded", isOpen ? "true" : "false");
      listEl.hidden = !isOpen;
    }

    sectionEntries.forEach(function (entry) {
      var group = entry.group;
      var sectionLi = document.createElement("li");
      sectionLi.className = "slabs-sidebar-section";

      var listId = "slabs-sidebar-section-" + entry.idx;

      var toggleBtn = document.createElement("button");
      toggleBtn.type = "button";
      toggleBtn.className = "slabs-section-toggle";
      toggleBtn.setAttribute("aria-controls", listId);

      var titleSpan = document.createElement("span");
      titleSpan.className = "slabs-section-title";
      titleSpan.textContent = group.title;

      toggleBtn.appendChild(titleSpan);
      toggleBtn.insertAdjacentHTML(
        "beforeend",
        '<svg class="slabs-section-chevron" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg" aria-hidden="true">' +
          '<path d="M6.25 11L9.25 8L6.25 5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"></path>' +
          "</svg>"
      );

      var listEl = document.createElement("ul");
      listEl.id = listId;
      listEl.className = "slabs-section-items";

      group.items.forEach(function (item) {
        listEl.appendChild(item);
      });

      var startOpen = entry.hasActive || (!anyActiveGroup && entry.idx === 0);
      setSectionOpen(sectionLi, toggleBtn, listEl, startOpen);

      toggleBtn.addEventListener("click", function () {
        var isOpen = toggleBtn.getAttribute("aria-expanded") === "true";
        setSectionOpen(sectionLi, toggleBtn, listEl, !isOpen);
      });

      sectionLi.appendChild(toggleBtn);
      sectionLi.appendChild(listEl);

      if (group.partLi && group.partLi.parentNode) {
        group.partLi.parentNode.replaceChild(sectionLi, group.partLi);
      } else {
        chapterList.insertBefore(sectionLi, chapterList.firstChild);
      }
    });

    setupCollapsibleOnThisPage(chapterList);
    chapterList.setAttribute("data-slabs-collapsible", "true");
  }

  function setupCollapsibleOnThisPage(chapterList) {
    var lists = chapterList.querySelectorAll(".on-this-page");
    for (var i = 0; i < lists.length; i++) {
      (function (onThisPage, idx) {
        if (onThisPage.getAttribute("data-slabs-collapsible") === "true") return;
        var chapterItem = onThisPage.parentElement;
        if (!chapterItem || chapterItem.tagName !== "LI") return;
        var wrapper = chapterItem.querySelector(":scope > .chapter-link-wrapper");
        if (!wrapper || wrapper.querySelector(".slabs-page-toggle")) return;

        var listId = "slabs-on-this-page-" + idx;
        onThisPage.id = listId;

        var toggleBtn = document.createElement("button");
        toggleBtn.type = "button";
        toggleBtn.className = "slabs-page-toggle";
        toggleBtn.setAttribute("aria-controls", listId);
        toggleBtn.setAttribute("aria-expanded", "true");
        toggleBtn.setAttribute("aria-label", "Toggle page headings");
        toggleBtn.setAttribute("title", "Toggle page headings");
        toggleBtn.innerHTML =
          '<svg class="slabs-section-chevron" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg" aria-hidden="true">' +
          '<path d="M6.25 11L9.25 8L6.25 5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"></path>' +
          "</svg>";

        chapterItem.classList.add("slabs-page-collapsible", "is-open");

        toggleBtn.addEventListener("click", function () {
          var isOpen = toggleBtn.getAttribute("aria-expanded") === "true";
          var nextOpen = !isOpen;
          chapterItem.classList.toggle("is-open", nextOpen);
          toggleBtn.setAttribute("aria-expanded", nextOpen ? "true" : "false");
          onThisPage.hidden = !nextOpen;
        });

        wrapper.appendChild(toggleBtn);
        onThisPage.setAttribute("data-slabs-collapsible", "true");
      })(lists[i], i);
    }
  }

  function init() {
    // Remove mdBook's multi-theme picker, edit pencil button, and top-bar print icon (and their wrapper links) from the DOM.
    ["mdbook-theme-toggle", "mdbook-theme-list", "git-edit-button", "print-button"].forEach(
      function (id) {
        var el = document.getElementById(id);
        if (!el) return;
        if ((id === "git-edit-button" || id === "print-button") && el.parentElement && el.parentElement.tagName === "A") {
          el.parentElement.remove();
        } else {
          el.remove();
        }
      }
    );

    var loc = detectLocation();
    mountBrandLogo(loc);

    var rightButtons = document.querySelector(".menu-bar .right-buttons");
    if (rightButtons && !document.getElementById("slabs-topbar-controls")) {
      var controls = document.createElement("div");
      controls.id = "slabs-topbar-controls";
      controls.className = "slabs-topbar-controls";

      // Move mdBook's search icon to the left of the version selector on the right side.
      var searchToggle = document.getElementById("mdbook-search-toggle");
      if (searchToggle) {
        searchToggle.classList.add("slabs-search-toggle");
        controls.appendChild(searchToggle);
      }

      var versionSelect = document.createElement("select");
      versionSelect.id = "slabs-version-select";
      versionSelect.className = "slabs-version-select";
      versionSelect.setAttribute("aria-label", "Documentation version");
      controls.appendChild(versionSelect);

      var themeToggle = createThemeToggle();
      controls.appendChild(themeToggle);

      var gitRepoEl =
        document.getElementById("git-repository-button") ||
        rightButtons.querySelector('a[href*="github.com/slabsframework/slabs"]');
      var gitRepoLink = gitRepoEl ? gitRepoEl.closest("a") || gitRepoEl : null;
      if (gitRepoLink) {
        gitRepoLink.classList.add("slabs-git-link");
        controls.appendChild(gitRepoLink);
      }

      rightButtons.insertBefore(controls, rightButtons.firstChild);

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
    } else {
      updateGithubSourceLink(loc, DEFAULT_VERSIONS.latest);
    }

    setupCollapsibleSidebar();
    renderPageNavAndFooter(loc);

    // Apply initial theme preference (defaults to system).
    var initialPref = getSavedPreference();
    applyTheme(initialPref, false);

    // Follow OS theme changes whenever preference is "system".
    if (window.matchMedia) {
      var mq = window.matchMedia("(prefers-color-scheme: dark)");
      var onChange = function () {
        if (getSavedPreference() === "system") {
          applyTheme("system", false);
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
