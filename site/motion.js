// The home page's top bar: its links mark the part you're reading. (The one
// entrance, the first screen's, is CSS.)
{
  // A link to a part of this page, by the part's id, whether it is written
  // "#models" or "/#models".
  const links = new Map();
  for (const a of document.querySelectorAll("nav.links a[href]")) {
    const href = a.getAttribute("href");
    const at = href.indexOf("#");
    if (at >= 0 && (at === 0 || href.slice(0, at) === "/")) links.set(href.slice(at + 1), a);
  }
  // The feature cards without a link of their own belong to Features.
  const owner = { review: "features", approvals: "features", background: "features", memory: "features" };
  if ("IntersectionObserver" in window && links.size) {
    const spy = new IntersectionObserver((entries) => {
      for (const e of entries) {
        if (!e.isIntersecting) continue;
        for (const a of links.values()) a.removeAttribute("aria-current");
        links.get(owner[e.target.id] ?? e.target.id)?.setAttribute("aria-current", "true");
      }
    }, { rootMargin: "-45% 0px -50% 0px" });
    // (The first screen and the last part too, so they clear the mark.)
    for (const part of document.querySelectorAll("main > .hero, #features, .feature[id], #iphone, #get")) spy.observe(part);
  }
}
