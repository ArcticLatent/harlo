# harlo.run

The website: plain HTML and CSS, no build step. Cloudflare serves this folder
as it is (`wrangler.jsonc` at the repository's root: Workers static assets;
`_redirects`, `_headers`; `/download` is `download.html`; this file isn't served).

- The front page: the headline, what Harlo is and the two buttons, then the app's picture in a
  window frame, running on under the screen's end; three figures; five feature cards (the feature
  in words beside its illustration, `assets/art-*.webp`, with the app's own picture of it: across
  the card for the diff and for Models, which shows two; in the text's column, before the button,
  for Approvals and Memory; the Server card has the sidebar's menu of servers in the
  illustration's place); the iPhone card with four of the avatars (`assets/avatar-*.webp`); a
  closing band with the download; and a footer. The app's pictures in the cards are shown near
  the size the app draws them. The first screen's picture and the documentation's figures open
  at full size when pressed.
- The top bar's links to parts of the front page are marked as the page scrolls (`motion.js`);
  Plugins, a part of the documentation, follows Docs.
- The Observatory scene (`assets/scene-dark-1920.webp`, `scene-light-1920.webp`, and `-3840` of
  each for wide or dense screens) stays in the window on every page
  while the page scrolls over it: its sky under the top, its ground along the bottom. Behind pages
  of text it is faint. The footer is centred, in the scene's empty middle just over its horizon.
  The scene is as wide as the window. Its background is the page's own colour, so it has no edge.
  Words that would have only the scene behind them sit on a soft plate of the page's colour: the
  first screen's text and the section headings each on their own, a page of text as a whole. In
  a window narrower than 1700px the scene doesn't follow the page: the sky belongs to the first
  screen and the ground is the picture at the page's end; a phone has the ground alone, showing
  its left side. In dark, the page is black like the painting's own background, and the scene is
  blended so it only lightens the page.
- The theme builder (`theme-builder.html`, `.css`, `.js`) edits a Harlo theme colour by colour on a
  picture of the window drawn in HTML, and downloads the file Settings → Appearance imports. Its
  themes and keys are in `builder-themes.js`, which `tools/site-themes.py` writes from the bundled
  themes; harlo-core's tests fail while it is out of date. `theme-harlo.js` is Harlo's colour
  rules, step for step: how it makes the colours a theme leaves out and moves the ones that don't
  read. harlo-core's `theme_website` test runs it with node on every bundled theme and compares
  each colour, so change it with harlo-core's theme code. Work in progress is kept in the
  browser's local storage.
- The ComfyUI plugin's page (`plugins/comfyui.html`, at `/plugins/comfyui`) is laid out like the
  documentation. Its pictures (`assets/comfyui-*.webp`) and video (`assets/comfyui-cabin.mp4`) come
  from one real conversation with GPT-6.2 Sol and a scratch ComfyUI, shown in a dark and a light
  window at once: `tools/real/comfyui-docs.py` (`up`, `talk`, `shoot`, `cut`). Its "You write"
  boxes are the prompts that conversation typed.
- Pictures keep their names when they are taken again, and browsers keep them for a week
  (`_headers`). The pages name them with a version, such as `?v=2`: raise a picture's version in
  every page when it changes, or returning visitors see the earlier one.
- The logo: `assets/mark.svg` is the mark, `assets/wordmark.svg` the word, which `style.css` paints
  in the text's colour through a mask. `assets/logo.svg` and `logo-light.svg` are the whole logo.
  `assets/banner.webp` and `banner-light.webp` (the wordmark recoloured for light pages) are the
  README's first picture, and `og.png`, the picture links show, is the banner on the dark background.
- Desktop screenshots: `python3 -I tools/site-shots.py` takes them (a scratch
  server with a scripted model, a hidden display; 2880×1800 pictures of a
  1440×900 window, and a 760×940 window with the same scale for phone-sized
  pictures), dark and light, into `target/site-shots`. `python3 -I
  tools/site-shots.py cut` then writes the pictures below; its `CUTS` list
  says which part of which window each one is. The page shows the picture for
  its theme (the top bar's button, else the system's).
  - `assets/desktop-hero*.webp`: the whole window 1102 px wide, with `-2x` at full size, for
    the first screen, where `style.css` draws a window frame around it.
  - `docs/readme/*.webp` (outside this folder, so not served): the README's pictures. A README
    has no style sheet, so `cut` draws the frame into them: whole windows in the same window
    frame (`README_SHOTS`), and the iPhone's Dashboard with the phone's edge.
  - `assets/card-*.webp`: the pictures in the front page's feature cards (the diff, an approval,
    the local models that fit, the sidebar's menu of servers, the notes in Settings → Memory),
    cut on the edges of rows; on a phone a card shows the narrow cut of the same thing
    (`card-*-narrow`, `crop-*-narrow`). `card-approval-col` is the whole approval card from the
    narrow window, which fits the text's column.
  - `assets/crop-*.webp`: the part of a window a section of the documentation is
    about, cut at full size so its text stays readable: the diff, the approval
    under the files just changed and Settings → Providers. `crop-*-narrow` is a
    smaller cut for phones, from the narrow window; `crop-hero-narrow` is the
    first screen's picture on a phone.
- iPhone screenshot: the iOS workflow's `screenshots` artifact (the app's
  `-tour` mode), downloaded into `target/ios-shots`; the same `cut` writes
  the Dashboard 660 px wide as `assets/iphone-dashboard.webp` and `-light`.
- The start and idle figures: `tools/startup-time.py`.
- Fonts: Fredoka and Maple Mono from `crates/harlo/ui/fonts` (Maple Mono's
  medium weight from its release), subset to woff2 with fontTools, without the
  code font's ligatures (served from here, no font service).
- The site's pictures were taken at the app's design text size. The app now starts a size
  larger, so take new ones with `HARLO_SHOTS_TEXT=small` or they won't match the rest.
- The download page asks GitHub's API for the latest release's files, marks the system a
  download was last taken for (remembered in the browser), and gives each command a Copy button.
- The documentation's list of parts is in five groups. `docs.js` puts each part's topics (its
  `h3` headings) under it while it is read, and the box above the list finds parts and topics
  by name. On a phone the tables become lists (a three-column table names its middle cell with
  `data-label`), and a Contents button stays in the corner.
- Until the iPhone app is in the App Store, the front page, `docs.html#iphone`, `support.html`
  and `download.js` each say it is coming soon. Take those lines out together on release.
