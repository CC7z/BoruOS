(function () {
  "use strict";

  const params = new URLSearchParams(window.location.search);
  const initialApp = params.get("app") || "hub";
  const initialTheme = params.get("theme");

  const state = {
    apps: [],
    activeSlug: initialApp,
    category: "Tumu",
    query: "",
    theme: initialTheme === "light" || initialTheme === "dark" ? initialTheme : "dark",
  };

  const els = {
    root: document.documentElement,
    topbarTitle: document.getElementById("topbar-title"),
    cacheSummary: document.getElementById("cache-summary"),
    backHubBtn: document.getElementById("back-hub-btn"),
    themeToggleBtn: document.getElementById("theme-toggle-btn"),
    errorBanner: document.getElementById("error-banner"),
    errorBannerText: document.getElementById("error-banner-text"),
    hubView: document.getElementById("hub-view"),
    searchInput: document.getElementById("search-input"),
    categoryTabs: document.getElementById("category-tabs"),
    appList: document.getElementById("app-list"),
    emptyState: document.getElementById("empty-state"),
    resetFilterBtn: document.getElementById("reset-filter-btn"),
    appView: document.getElementById("app-view"),
    appName: document.getElementById("app-name"),
    appCategory: document.getElementById("app-category"),
    appCacheBadge: document.getElementById("app-cache-badge"),
    appSummary: document.getElementById("app-summary"),
    syncAppBtn: document.getElementById("sync-app-btn"),
    openWebBtn: document.getElementById("open-web-btn"),
    appFrame: document.getElementById("app-frame"),
    appPlaceholder: document.getElementById("app-placeholder"),
    placeholderTitle: document.getElementById("placeholder-title"),
    placeholderDesc: document.getElementById("placeholder-desc"),
    placeholderCli: document.getElementById("placeholder-cli"),
    placeholderSyncBtn: document.getElementById("placeholder-sync-btn"),
    placeholderWebBtn: document.getElementById("placeholder-web-btn"),
  };

  function setTheme(theme) {
    state.theme = theme === "light" ? "light" : "dark";
    els.root.setAttribute("data-theme", state.theme);
    els.themeToggleBtn.textContent =
      state.theme === "light" ? "Tema: Kum Beji" : "Tema: RAL 7016";
    try {
      window.localStorage.setItem("boru_artcraft_theme", state.theme);
    } catch (_) {}
  }

  function initTheme() {
    if (initialTheme === "light" || initialTheme === "dark") {
      setTheme(initialTheme);
      return;
    }
    try {
      const saved = window.localStorage.getItem("boru_artcraft_theme");
      if (saved === "light" || saved === "dark") {
        setTheme(saved);
        return;
      }
    } catch (_) {}
    setTheme("dark");
  }

  function showError(msg) {
    if (!msg) {
      els.errorBanner.hidden = true;
      els.errorBannerText.textContent = "";
      return;
    }
    els.errorBannerText.textContent = msg;
    els.errorBanner.hidden = false;
  }

  function updateSummaryBadge() {
    const cachedCount = state.apps.filter((a) => a.cached || a.native_installed).length;
    els.cacheSummary.textContent = cachedCount + " / " + state.apps.length + " Hazir";
  }

  function getCategories() {
    const set = new Set(["Tumu"]);
    state.apps.forEach((a) => set.add(a.category));
    return Array.from(set);
  }

  function renderTabs() {
    els.categoryTabs.innerHTML = "";
    getCategories().forEach((cat) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "boru-tab" + (state.category === cat ? " is-active" : "");
      btn.setAttribute("role", "tab");
      btn.setAttribute("aria-selected", state.category === cat ? "true" : "false");
      btn.textContent = cat === "Tumu" ? "Tümü (" + state.apps.length + ")" : cat;
      btn.addEventListener("click", () => {
        state.category = cat;
        renderTabs();
        renderHubList();
      });
      els.categoryTabs.appendChild(btn);
    });
  }

  function filteredApps() {
    const q = state.query.trim().toLowerCase();
    return state.apps.filter((app) => {
      if (state.category !== "Tumu" && app.category !== state.category) {
        return false;
      }
      if (!q) {
        return true;
      }
      return (
        app.name.toLowerCase().includes(q) ||
        app.slug.toLowerCase().includes(q) ||
        app.category.toLowerCase().includes(q) ||
        app.summary.toLowerCase().includes(q)
      );
    });
  }

  async function syncBundle(slug) {
    showError("");
    els.syncAppBtn.disabled = true;
    els.placeholderSyncBtn.disabled = true;
    const prevText = els.placeholderSyncBtn.textContent;
    els.placeholderSyncBtn.textContent = "Senkronize ediliyor...";
    try {
      const res = await fetch("/api/sync/" + encodeURIComponent(slug), { method: "POST" });
      const data = await res.json();
      if (!res.ok || !data.ok) {
        throw new Error(data.error || "Paket indirilemedi.");
      }
      await loadApps();
      openSlug(slug);
    } catch (err) {
      showError(err && err.message ? err.message : "Çevrimdışı paket senkronizasyonu başarısız oldu.");
    } finally {
      els.syncAppBtn.disabled = false;
      els.placeholderSyncBtn.disabled = false;
      els.placeholderSyncBtn.textContent = prevText;
    }
  }

  function renderHubList() {
    const items = filteredApps();
    els.appList.innerHTML = "";

    if (items.length === 0) {
      els.emptyState.hidden = false;
      return;
    }
    els.emptyState.hidden = true;

    items.forEach((app) => {
      const row = document.createElement("article");
      row.className = "boru-row ac-row";

      const main = document.createElement("div");
      main.className = "ac-row-main boru-group-tight";

      const head = document.createElement("div");
      head.className = "ac-row-head";

      const title = document.createElement("h2");
      title.className = "ac-row-name boru-truncate";
      title.textContent = app.name;

      const catBadge = document.createElement("span");
      catBadge.className = "boru-badge";
      catBadge.textContent = app.category;

      const statusBadge = document.createElement("span");
      if (app.native_installed) {
        statusBadge.className = "boru-badge boru-badge-ok";
        statusBadge.textContent = "Yerel Binary";
      } else if (app.cached) {
        statusBadge.className = "boru-badge boru-badge-ok";
        statusBadge.textContent = "Çevrimdışı WASM";
      } else if (app.supports_wasm) {
        statusBadge.className = "boru-badge boru-badge-warn";
        statusBadge.textContent = "Önbellek Bekliyor";
      } else {
        statusBadge.className = "boru-badge";
        statusBadge.textContent = "Yerel Kurulum";
      }

      head.appendChild(title);
      head.appendChild(catBadge);
      head.appendChild(statusBadge);

      const desc = document.createElement("p");
      desc.className = "boru-caption boru-wrap";
      desc.style.margin = "0";
      desc.textContent = app.summary;

      main.appendChild(head);
      main.appendChild(desc);

      const actions = document.createElement("div");
      actions.className = "ac-row-actions";

      if (app.supports_wasm && !app.cached) {
        const syncBtn = document.createElement("button");
        syncBtn.type = "button";
        syncBtn.className = "boru-btn";
        syncBtn.textContent = "Önbelleğe Al";
        syncBtn.addEventListener("click", () => {
          openSlug(app.slug);
          syncBundle(app.slug);
        });
        actions.appendChild(syncBtn);
      }

      const openBtn = document.createElement("button");
      openBtn.type = "button";
      openBtn.className = "boru-btn boru-btn-primary";
      openBtn.textContent = "Aç";
      openBtn.addEventListener("click", () => openSlug(app.slug));
      actions.appendChild(openBtn);

      row.appendChild(main);
      row.appendChild(actions);
      els.appList.appendChild(row);
    });
  }

  function showAppPlaceholder(app, reason) {
    els.appFrame.hidden = true;
    els.appFrame.removeAttribute("src");
    els.appPlaceholder.hidden = false;
    els.placeholderTitle.textContent = app.name + " Yerel Kapsayıcı";
    els.placeholderDesc.textContent = reason;
    els.placeholderCli.textContent =
      "CLI senkronizasyon: boru-artcraft sync " +
      app.slug +
      "  |  Resmi Kaynak: https://github.com/" +
      app.repo;
    els.placeholderSyncBtn.hidden = !app.supports_wasm;
    els.placeholderWebBtn.onclick = function () {
      els.appPlaceholder.hidden = true;
      els.appFrame.hidden = false;
      els.appFrame.src = app.web_url;
    };
  }

  function openSlug(slug) {
    state.activeSlug = slug || "hub";
    const url = new URL(window.location.href);
    url.searchParams.set("app", state.activeSlug);
    window.history.replaceState({}, "", url.toString());

    if (state.activeSlug === "hub") {
      els.topbarTitle.textContent = "ArtCraft Paketi (17 Araç)";
      els.backHubBtn.hidden = true;
      els.hubView.hidden = false;
      els.appView.hidden = true;
      renderTabs();
      renderHubList();
      return;
    }

    const app = state.apps.find((a) => a.slug === state.activeSlug);
    if (!app) {
      showError("Bilinmeyen ArtCraft aracı: " + state.activeSlug);
      openSlug("hub");
      return;
    }

    els.topbarTitle.textContent = app.name;
    els.backHubBtn.hidden = false;
    els.hubView.hidden = true;
    els.appView.hidden = false;

    els.appName.textContent = app.name;
    els.appCategory.textContent = app.category;
    els.appSummary.textContent = app.summary;

    els.syncAppBtn.hidden = !app.supports_wasm;
    els.syncAppBtn.onclick = () => syncBundle(app.slug);
    els.placeholderSyncBtn.onclick = () => syncBundle(app.slug);
    els.openWebBtn.onclick = () => {
      els.appPlaceholder.hidden = true;
      els.appFrame.hidden = false;
      els.appFrame.src = app.web_url;
    };

    if (app.cached) {
      els.appCacheBadge.className = "boru-badge boru-badge-ok";
      els.appCacheBadge.textContent = "Çevrimdışı Hazır";
      els.appPlaceholder.hidden = true;
      els.appFrame.hidden = false;
      els.appFrame.src = "/bundles/" + encodeURIComponent(app.slug) + "/index.html";
    } else if (app.supports_wasm) {
      els.appCacheBadge.className = "boru-badge boru-badge-warn";
      els.appCacheBadge.textContent = "Önbellek Yok";
      showAppPlaceholder(
        app,
        "Bu aracın yerel çevrimdışı WASM paketi henüz indirilmedi. GitHub Release üzerinden tek tıkla önbelleğe alabilir veya doğrudan Web oturumunu yerel kapsayıcı içinde açabilirsiniz."
      );
    } else {
      els.appCacheBadge.className = "boru-badge";
      els.appCacheBadge.textContent = "Yerel Native";
      showAppPlaceholder(
        app,
        app.name +
          " tarayıcı WASM derlemesi yerine yerel Rust ikilisi olarak çalışır. Aşağıdan resmi kurulum veya proje sayfasını açabilirsiniz."
      );
    }
  }

  async function loadApps() {
    const res = await fetch("/api/apps");
    if (!res.ok) {
      throw new Error("ArtCraft kataloğu yüklenemedi (HTTP " + res.status + ").");
    }
    const payload = await res.json();
    state.apps = Array.isArray(payload.apps) ? payload.apps : [];
    updateSummaryBadge();
  }

  async function boot() {
    initTheme();

    els.themeToggleBtn.addEventListener("click", () => {
      setTheme(state.theme === "light" ? "dark" : "light");
    });

    els.backHubBtn.addEventListener("click", () => openSlug("hub"));

    els.searchInput.addEventListener("input", (ev) => {
      state.query = ev.target.value || "";
      renderHubList();
    });

    els.resetFilterBtn.addEventListener("click", () => {
      state.category = "Tumu";
      state.query = "";
      els.searchInput.value = "";
      renderTabs();
      renderHubList();
    });

    try {
      await loadApps();
      openSlug(state.activeSlug);
    } catch (err) {
      showError(err && err.message ? err.message : "Kapsayıcı başlatılamadı.");
    }
  }

  boot();
})();
