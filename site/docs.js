// The documentation's list of parts: it marks the part you're reading, shows
// that part's topics under it, and finds a topic by name.
{
  const toc = document.querySelector(".toc");
  const parts = new Map([...toc.querySelectorAll("ol > li > a")].map((a) => [a.getAttribute("href").slice(1), a]));

  // Each part's topics (its smaller headings), under its link.
  for (const [id, link] of parts) {
    const topics = [...document.querySelectorAll(`#${CSS.escape(id)} h3[id]`)];
    if (!topics.length) continue;
    const list = document.createElement("ul");
    list.className = "sub";
    for (const h of topics) {
      const item = document.createElement("li");
      const a = document.createElement("a");
      a.href = "#" + h.id;
      a.textContent = h.textContent;
      item.appendChild(a);
      list.appendChild(item);
    }
    link.parentElement.appendChild(list);
  }

  if ("IntersectionObserver" in window && parts.size) {
    const spy = new IntersectionObserver((entries) => {
      for (const e of entries) {
        if (!e.isIntersecting) continue;
        for (const a of parts.values()) a.removeAttribute("aria-current");
        parts.get(e.target.id)?.setAttribute("aria-current", "true");
      }
    }, { rootMargin: "-20% 0px -70% 0px" });
    for (const id of parts.keys()) {
      const part = document.getElementById(id);
      if (part) spy.observe(part);
    }
  }

  // Finding: the parts and topics whose names have every word typed.
  const find = toc.querySelector(".find");
  const none = toc.querySelector(".none");
  find.hidden = false;
  find.querySelector("input").addEventListener("input", (e) => {
    const words = e.target.value.toLowerCase().split(/\s+/).filter(Boolean);
    const has = (el) => words.every((w) => el.textContent.toLowerCase().includes(w));
    toc.classList.toggle("finding", words.length > 0);
    let found = 0;
    for (const list of toc.querySelectorAll(":scope > ol")) {
      let shown = 0;
      for (const item of list.children) {
        const link = item.querySelector(":scope > a");
        let topics = 0;
        for (const topic of item.querySelectorAll(".sub li")) {
          topic.hidden = words.length > 0 && !has(topic);
          if (!topic.hidden) topics += 1;
        }
        item.hidden = words.length > 0 && !has(link) && !topics;
        if (!item.hidden) shown += 1;
      }
      list.hidden = !shown;
      list.previousElementSibling.hidden = !shown;
      found += shown;
    }
    none.hidden = found > 0;
  });
}
