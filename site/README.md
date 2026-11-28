# harlo.run

The website: plain HTML and CSS, no build step. Cloudflare serves this folder
as it is (`wrangler.jsonc` at the repository's root: Workers static assets;
`_redirects`, `_headers`; `/download` is `download.html`; this file isn't served).

- The front page follows the design in the mockups: the Observatory scene behind the headline
  (`assets/observatory.webp`, `-light`), the app's picture in a window frame, three figures, three
  cards, the iPhone card with four of the avatars (`assets/avatar-*.webp`), and a footer.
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
  - `assets/desktop-*.webp`: whole windows at 1440×900 (the README's), and
    `desktop-hero*` 1102 px wide, with `-2x` at full size, for the first screen.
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
- The download page asks GitHub's API for the latest release's files.
