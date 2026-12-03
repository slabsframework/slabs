// Keep only System, Light, and Dark in the mdBook theme picker (Rust Foundation palette).
(function () {
  function configureThemeMenu() {
    var autoBtn = document.getElementById("mdbook-theme-default_theme");
    if (autoBtn) autoBtn.textContent = "System";

    var lightBtn = document.getElementById("mdbook-theme-light");
    if (lightBtn) lightBtn.textContent = "Light";

    var darkBtn = document.getElementById("mdbook-theme-coal");
    if (darkBtn) darkBtn.textContent = "Dark";

    ["rust", "navy", "ayu"].forEach(function (id) {
      var btn = document.getElementById("mdbook-theme-" + id);
      if (btn && btn.parentElement) {
        btn.parentElement.remove();
      }
    });

    // Normalize any previously saved legacy theme name to light or coal (dark).
    try {
      var saved = localStorage.getItem("mdbook-theme");
      if (saved === "rust") {
        localStorage.setItem("mdbook-theme", "light");
        document.documentElement.classList.remove("rust");
        document.documentElement.classList.add("light");
      } else if (saved === "navy" || saved === "ayu") {
        localStorage.setItem("mdbook-theme", "coal");
        document.documentElement.classList.remove("navy", "ayu");
        document.documentElement.classList.add("coal");
      }
    } catch (_) {}
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", configureThemeMenu);
  } else {
    configureThemeMenu();
  }
})();
