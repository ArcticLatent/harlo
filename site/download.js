// The release's own files (their names carry the version), and the system
// this browser is on. Without either, the links go to the latest release.
(function () {
  const ua = navigator.userAgent;
  const iphone = /iPhone|iPod/.test(ua) || (/iPad|Macintosh/.test(ua) && navigator.maxTouchPoints > 1);
  const linux = /Linux|X11/.test(ua) && !/Android/.test(ua);
  const mac = /Macintosh/.test(ua) && !iphone;
  const pick = document.getElementById("pick");
  const say = (title, text, buttons) => {
    document.getElementById("pick-title").textContent = title;
    document.getElementById("pick-text").textContent = text;
    const cta = document.getElementById("pick-cta");
    for (const [label, href, primary] of buttons) {
      const a = document.createElement("a");
      a.className = primary ? "btn primary" : "btn";
      a.href = href;
      a.textContent = label;
      cta.appendChild(a);
    }
    pick.hidden = false;
  };
  if (iphone) {
    say("On an iPhone?", "Get the app, then pair it with Harlo on your computer.", [["Get it from the App Store", "https://apps.apple.com/app/harlo-coding-agents/id6822811546", true]]);
  } else if (!linux && !mac) {
    say("Harlo is for Linux and macOS", "It has an iPhone app to follow it from. Open this page on your Linux computer or Mac, or pick its file below.", []);
  }
  // A distribution in the user agent (some browsers say).
  const distro = /Ubuntu|Debian|Mint/i.test(ua) ? "deb" : /Fedora|SUSE|Red Hat/i.test(ua) ? "rpm" : /Arch|Manjaro/i.test(ua) ? "arch" : mac ? "mac" : "";
  // The system picked here before wins; a download picks its system and is remembered.
  const systems = [...document.querySelectorAll(".system")];
  const mark = (kind) => { for (const s of systems) s.toggleAttribute("data-picked", s.dataset.kind === kind); };
  let saved = "";
  try { saved = localStorage.getItem("system") || ""; } catch {}
  const known = systems.some((s) => s.dataset.kind === saved);
  if (known || ((linux || mac) && distro)) mark(known ? saved : distro);
  for (const s of systems) {
    s.querySelector(".btn").addEventListener("click", () => {
      mark(s.dataset.kind);
      try { localStorage.setItem("system", s.dataset.kind); } catch {}
    });
  }

  // Each command has a button that copies it.
  if (navigator.clipboard) {
    for (const pre of document.querySelectorAll(".system pre")) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "copy";
      button.textContent = "Copy";
      button.setAttribute("aria-live", "polite");
      button.addEventListener("click", () => {
        navigator.clipboard.writeText(pre.querySelector("code").textContent).then(() => {
          button.textContent = "Copied";
          setTimeout(() => { button.textContent = "Copy"; }, 1600);
        }).catch(() => {});
      });
      pre.appendChild(button);
    }
  }

  // The Mac's disk image joins a release after its Linux packages, so each
  // file comes from the newest release that has it.
  fetch("https://api.github.com/repos/ArcticLatent/harlo/releases?per_page=20", { headers: { Accept: "application/vnd.github+json" } })
    .then((r) => (r.ok ? r.json() : Promise.reject(r.status)))
    .then((all) => {
      const releases = all.filter((r) => !r.draft && !r.prerelease);
      const assets = releases.flatMap((r) => r.assets || []);
      const match = {
        deb: (n) => n.endsWith("_amd64.deb"),
        rpm: (n) => n.endsWith(".x86_64.rpm"),
        arch: (n) => n.endsWith("-x86_64.pkg.tar.zst"),
        appimage: (n) => n.endsWith("-x86_64.AppImage"),
        mac: (n) => /^Harlo-.*-arm64\.dmg$/.test(n),
      };
      for (const [kind, is] of Object.entries(match)) {
        const asset = assets.find((a) => is(a.name));
        if (!asset) continue;
        document.querySelector(`[data-file="${kind}"]`).href = asset.browser_download_url;
        const name = document.querySelector(`[data-name="${kind}"]`);
        name.textContent = `${asset.name} · ${(asset.size / 1048576).toFixed(0)} MB`;
      }
      const v = (releases[0]?.tag_name || "").replace(/^v/, "");
      if (v) document.getElementById("version").textContent = "Harlo " + v;
    })
    .catch(() => {});
})();
