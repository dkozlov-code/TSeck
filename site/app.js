(() => {
  "use strict";
  window.__tseckInit = true;

  const header = document.getElementById("site-header");
  const nav = document.getElementById("nav");
  const menuToggle = document.getElementById("menu-toggle");

  const onScroll = () => {
    if (!header) return;
    header.classList.toggle("scrolled", window.scrollY > 12);
  };
  onScroll();
  window.addEventListener("scroll", onScroll, { passive: true });

  if (menuToggle && nav) {
    const setMenu = (open) => {
      nav.classList.toggle("open", open);
      menuToggle.setAttribute("aria-expanded", String(open));
      document.body.classList.toggle("menu-open", open);
    };
    menuToggle.addEventListener("click", () => {
      setMenu(!nav.classList.contains("open"));
    });
    nav.querySelectorAll("a").forEach((link) => {
      link.addEventListener("click", () => setMenu(false));
    });
    document.addEventListener("click", (event) => {
      if (!nav.classList.contains("open")) return;
      if (nav.contains(event.target) || menuToggle.contains(event.target)) return;
      setMenu(false);
    });
    window.addEventListener("keydown", (event) => {
      if (event.key === "Escape") setMenu(false);
    });
    window.addEventListener("resize", () => {
      if (window.innerWidth > 860) setMenu(false);
    });
  }

  const revealNodes = Array.from(document.querySelectorAll(".reveal"));
  if ("IntersectionObserver" in window) {
    const revealObserver = new IntersectionObserver(
      (entries) => {
        entries.forEach((entry) => {
          if (!entry.isIntersecting) return;
          entry.target.classList.add("in-view");
          revealObserver.unobserve(entry.target);
        });
      },
      { threshold: 0.12, rootMargin: "0px 0px -40px 0px" }
    );
    revealNodes.forEach((node) => revealObserver.observe(node));

    const navLinks = Array.from(document.querySelectorAll(".nav a[href^='#']"));
    const sections = navLinks
      .map((link) => document.querySelector(link.getAttribute("href")))
      .filter(Boolean);
    if (sections.length > 0) {
      const navObserver = new IntersectionObserver(
        (entries) => {
          entries.forEach((entry) => {
            if (!entry.isIntersecting) return;
            const id = `#${entry.target.id}`;
            navLinks.forEach((link) =>
              link.classList.toggle("active", link.getAttribute("href") === id)
            );
          });
        },
        { rootMargin: "-40% 0px -55% 0px", threshold: 0 }
      );
      sections.forEach((section) => navObserver.observe(section));
    }
  } else {
    revealNodes.forEach((node) => node.classList.add("in-view"));
  }

  /* Download section: latest stable GitHub release per platform */
  const RELEASES_API =
    "https://api.github.com/repos/dkozlov-code/TSeck/releases/latest";
  const RELEASES_PAGE =
    "https://github.com/dkozlov-code/TSeck/releases/latest";
  const FALLBACK_VERSION = "v1.0.0";
  const RELEASE_BASE =
    "https://github.com/dkozlov-code/TSeck/releases/download";

  const PLATFORMS = {
    macos: {
      name: "macOS · Apple Silicon",
      short: "macOS",
      icon: "#i-apple",
      suffix: "macos-aarch64.app.zip",
      button: "Скачать для macOS",
    },
    windows: {
      name: "Windows · x86_64",
      short: "Windows",
      icon: "#i-windows",
      suffix: "windows-x86_64.exe",
      button: "Скачать для Windows",
    },
    "linux-amd64": {
      name: "Linux · amd64 (.deb)",
      short: "Linux amd64",
      icon: "#i-linux",
      suffix: "ubuntu-amd64.deb",
      button: "Скачать для Linux amd64",
    },
    "linux-arm64": {
      name: "Linux · arm64 (.deb)",
      short: "Linux arm64",
      icon: "#i-linux",
      suffix: "ubuntu-arm64.deb",
      button: "Скачать для Linux arm64",
    },
  };

  let currentPlatform = "macos";
  let latestRelease = null;
  let releaseFailed = false;

  const $ = (id) => document.getElementById(id);
  const formatBytes = (bytes) => {
    if (!Number.isFinite(bytes) || bytes <= 0) return "";
    if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} КБ`;
    return `${(bytes / (1024 * 1024)).toFixed(1)} МБ`;
  };
  const formatDate = (iso) => {
    if (!iso) return "";
    const date = new Date(iso);
    if (Number.isNaN(date.getTime())) return "";
    return new Intl.DateTimeFormat("ru-RU", {
      day: "numeric",
      month: "long",
      year: "numeric",
    }).format(date);
  };
  const fileNameFor = (platform, version) =>
    `tseck-${version}-${PLATFORMS[platform].suffix}`;

  function findAsset(platform, assets) {
    const suffix = PLATFORMS[platform].suffix.toLowerCase();
    return assets.find((asset) => asset.name.toLowerCase().endsWith(suffix));
  }

  function renderDownload() {
    const p = PLATFORMS[currentPlatform];
    const iconUse = document.querySelector("#download-os-icon use");
    if (iconUse) iconUse.setAttribute("href", p.icon);
    $("download-os-name").textContent = p.name;

    const releaseLabel = $("release-label");
    const fileNode = $("download-file");
    const button = $("download-button");
    const buttonLabel = $("download-button-label");
    const note = $("download-note");
    const card = document.querySelector(".download-card");

    const version = latestRelease?.tag_name || FALLBACK_VERSION;
    const assets = latestRelease?.assets || [];
    const asset = latestRelease ? findAsset(currentPlatform, assets) : null;
    const fallbackName = fileNameFor(currentPlatform, version);
    const fileName = asset?.name || fallbackName;
    fileNode.textContent = fileName;

    if (latestRelease) {
      const date = formatDate(latestRelease.published_at);
      releaseLabel.textContent = `Стабильная версия ${version}${date ? ` · ${date}` : ""}`;
      if (asset) {
        button.href = asset.browser_download_url;
        button.removeAttribute("target");
        button.removeAttribute("rel");
        buttonLabel.textContent = p.button;
        card.classList.add("is-ready");
        const size = formatBytes(asset.size);
        note.innerHTML = `<svg class="icon"><use href="#i-spark"/></svg><span>Версия ${version}${size ? ` · ${size}` : ""}. Файл скачивается напрямую с GitHub Releases. Для работы понадобится выбранная LLM: OpenAI-совместимый API, OpenCode CLI или Codex CLI.</span>`;
        return;
      }
      button.href = latestRelease.html_url || RELEASES_PAGE;
      button.target = "_blank";
      button.rel = "noopener";
      buttonLabel.textContent = "Открыть релиз на GitHub";
      card.classList.remove("is-ready");
      note.innerHTML = `<svg class="icon"><use href="#i-spark"/></svg><span>В релизе ${version} пока не найден файл для этой платформы. Откройте страницу релиза, чтобы посмотреть все доступные сборки.</span>`;
      return;
    }

    // API unavailable (rate limit / offline): use direct link for current stable v1.0.0.
    const directName = fileNameFor(currentPlatform, FALLBACK_VERSION);
    fileNode.textContent = directName;
    button.href = `${RELEASE_BASE}/${FALLBACK_VERSION}/${directName}`;
    button.removeAttribute("target");
    button.removeAttribute("rel");
    buttonLabel.textContent = p.button;
    card.classList.add("is-ready");
    releaseLabel.textContent = releaseFailed
      ? `Стабильная версия ${FALLBACK_VERSION}`
      : `Последняя стабильная версия`;
    note.innerHTML = `<svg class="icon"><use href="#i-spark"/></svg><span>Версия ${FALLBACK_VERSION}. Файл скачивается напрямую с GitHub Releases. Для работы понадобится выбранная LLM: OpenAI-совместимый API, OpenCode CLI или Codex CLI.</span>`;
  }

  document.querySelectorAll(".platform-tab").forEach((tab) => {
    tab.addEventListener("click", () => {
      currentPlatform = tab.dataset.platform;
      document.querySelectorAll(".platform-tab").forEach((item) => {
        const active = item === tab;
        item.classList.toggle("active", active);
        item.setAttribute("aria-selected", String(active));
      });
      renderDownload();
    });
  });

  renderDownload();
  fetch(RELEASES_API, { headers: { Accept: "application/vnd.github+json" } })
    .then((response) => {
      if (!response.ok) throw new Error(`GitHub API ${response.status}`);
      return response.json();
    })
    .then((release) => {
      if (!release || !release.tag_name) throw new Error("Bad release payload");
      latestRelease = release;
      const brandVersion = $("brand-version");
      if (brandVersion) brandVersion.textContent = release.tag_name;
      renderDownload();
    })
    .catch(() => {
      releaseFailed = true;
      renderDownload();
    });
})();
