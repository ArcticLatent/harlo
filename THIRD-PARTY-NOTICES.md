# Third-party notices

Harlo bundles the following assets. Rust crates are listed in `Cargo.lock`, and each carries its own licence.

## Inter (fonts)

`crates/harlo/ui/fonts/Inter-*.ttf`: the interface font. Copyright 2016 The Inter Project Authors. Version 4.1, the static TTF files of [its release](https://github.com/rsms/inter/releases/tag/v4.1), unchanged. `HarloReading-*.ttf` and `HarloHeading-Regular.ttf` in the same folder are modified copies made by `tools/reading-fonts.py`: the same letters with a larger line gap, so that messages are set with more room between their lines, under the family names "Harlo Reading" and "Harlo Heading". These fonts and the copies are licensed under the SIL Open Font License 1.1; the full text is in `crates/harlo/ui/fonts/Inter-OFL.txt`.

## JetBrains Mono (fonts)

`crates/harlo/ui/fonts/JetBrainsMono-*.ttf`: the code font, in the window and the iPhone app. Copyright 2020 The JetBrains Mono Project Authors. Version 2.304, the TTF files of [its release](https://github.com/JetBrains/JetBrainsMono/releases/tag/v2.304), unchanged. `HarloCode-*.ttf` and `HarloInline-*.ttf` in the same folder are modified copies made by `tools/reading-fonts.py`: the same letters with a larger line gap, or with larger ascent, descent and capital-height measures and positioning rules that leave room at the ends of a run, under the family names "Harlo Code" and "Harlo Inline". These fonts and the copies are licensed under the SIL Open Font License 1.1; the full text is in `crates/harlo/ui/fonts/JetBrainsMono-OFL.txt`.

## Fredoka (fonts)

`crates/harlo/ui/fonts/Fredoka-*.ttf`, and their subsets in `site/fonts/`: the wordmark's font in the window (its SemiBold), and the website's. Copyright 2016 The Fredoka Project Authors. Version 2.001, from the variable font in [Google Fonts](https://github.com/google/fonts/tree/a60a77e14f28abd4ef243a1b5dfc48df0cec5205/ofl/fredoka), cut with fontTools into four weights (400, 500, 600 and 700, at normal width), and given a font program that defines one empty function, so a renderer draws the letters at their designed widths instead of auto-hinting them. These fonts are licensed under the SIL Open Font License 1.1; the full text is in `crates/harlo/ui/fonts/Fredoka-OFL.txt`.

## Maple Mono (fonts)

`crates/harlo/ui/fonts/MapleMono-*.ttf`, and their subsets in `site/fonts/`: the website's code font. Copyright 2022 The Maple Mono Project Authors. Version 7.9, the hinted TTF files of [its release](https://github.com/subframe7536/maple-font/releases/tag/v7.9), unchanged. These fonts are licensed under the SIL Open Font License 1.1; the full text is in `crates/harlo/ui/fonts/MapleMono-OFL.txt`.

## Catppuccin Icons (file-type icons)

`crates/harlo/ui/file-icons/latte/*.svg` and `mocha/*.svg`: the file and folder icons, and the table of which name gets which in `crates/harlo/src/file_icons/table.rs`. They come from [Catppuccin's icon theme for VS Code](https://github.com/catppuccin/vscode-icons), release 1.26.0: its Latte flavour for light themes and its Mocha flavour for dark ones, the drawings unchanged, brought in by `tools/file-icons.py`. Copyright (c) 2023 Catppuccin and (c) 2023 thang-nm, under the MIT License; the full text is in `crates/harlo/ui/file-icons/LICENSE`.

## Slint (UI toolkit)

The window is drawn with [Slint](https://slint.dev), used under the Slint Royalty-free Desktop, Mobile, and Web Applications License 2.0 rather than an MIT/Apache licence. The app credits Slint in Settings, under About.

## SQLite

The layout database is built into the app through `rusqlite`'s bundled SQLite, which is in the public domain.

## Lucide (icon font)

The icon font is embedded through the `lucide-icons` crate. It is licensed under the ISC License:

> Copyright (c) for portions of Lucide are held by Cole Bemis 2013-2022 as part of Feather (MIT). All other copyright (c) for Lucide are held by Lucide Contributors 2022.
>
> Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies.
>
> THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

## Model provider logos

`crates/harlo/ui/images/providers/*.svg`. These are copied from OpenChamber and licensed under the MIT License; the full text is in `crates/harlo/ui/images/providers/OPENCHAMBER-LICENSE`. The logos are trademarks of their owners and are used only to show which provider a model comes from.

## Model provider logos in the iPhone app

`ios/Harlo/Shared/Shared.xcassets/Maker-*.imageset`, written by `tools/phone-provider-icons.py` from [Lobe Icons](https://github.com/lobehub/lobe-icons) (`@lobehub/icons-static-svg` 1.106.0); the tile colours behind them follow its avatars. The few providers Lobe Icons doesn't carry keep their earlier logos, from the set described above. Lobe Icons is licensed under the MIT License:

> Copyright (c) 2023 LobeHub
>
> Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

The logos are trademarks of their owners and are used only to show which provider a model comes from.

## Colour themes

`crates/harlo-core/themes/native/*.json`. These themes are written for Harlo in its own theme format. Each takes the colours of its own project's palette as a reference; no theme file of those projects is copied. The palettes are under the MIT License, except where the table says otherwise.

| Theme | Palette |
|---|---|
| Ayu Dark, Ayu Mirage, Ayu Light | https://github.com/ayu-theme/ayu-colors. Copyright (c) Konstantin Pschera, MIT |
| Catppuccin Mocha, Macchiato, Frappé, Latte | https://github.com/catppuccin/catppuccin. Copyright (c) 2021 Catppuccin, MIT |
| Dracula | https://github.com/dracula/dracula-theme. Copyright (c) 2023 Dracula Theme, MIT |
| Everforest Dark, Everforest Light | https://github.com/sainnhe/everforest. Copyright (c) 2019 sainnhe, MIT |
| Flexoki Dark, Flexoki Light | https://github.com/kepano/flexoki. Copyright (c) 2023 Steph Ango, MIT |
| GitHub Dark, GitHub Dark Dimmed, GitHub Light | https://github.com/primer/primitives. Copyright (c) 2018 GitHub Inc., MIT |
| Gruvbox Dark, Gruvbox Light | https://github.com/morhetz/gruvbox, by morhetz, which gives its licence as MIT/X11 |
| Kanagawa, Kanagawa Dragon | https://github.com/rebelot/kanagawa.nvim. Copyright (c) 2021 Tommaso Laurenzi, MIT |
| Material, Material Palenight, Material Lighter | The Material colours as https://github.com/kaicataldo/material.vim gives them. Copyright (c) 2017 Kai Cataldo, MIT |
| Monokai | Wimer Hazenberg's Monokai (https://monokai.nl), its colours as https://github.com/tinted-theming/schemes (Copyright (c) 2022 Tinted Theming, MIT) and https://github.com/microsoft/vscode (Copyright (c) 2015 - present Microsoft Corporation, MIT) give them |
| Nightfox, Dayfox | https://github.com/EdenEast/nightfox.nvim. Copyright (c) 2021 James Simpson, MIT |
| Nord, Nord Light | https://github.com/nordtheme/nord. Copyright (c) 2016-present Sven Greb, MIT |
| One Dark, One Light | https://github.com/atom/atom, `packages/one-dark-syntax` and `packages/one-light-syntax`. Copyright (c) 2011-2022 GitHub Inc., MIT |
| Rosé Pine, Rosé Pine Moon, Rosé Pine Dawn | https://github.com/rose-pine/rose-pine-theme. Copyright (c) 2023 Rosé Pine, MIT |
| Solarized Dark, Solarized Light | https://github.com/altercation/solarized. Copyright (c) 2011 Ethan Schoonover, MIT |
| Tokyo Night, Tokyo Night Storm, Tokyo Night Moon, Tokyo Night Light | https://github.com/tokyo-night/tokyo-night-vscode-theme. Copyright (c) 2018-present Enkia, MIT. Tokyo Night Moon's colours and the darker surfaces of the three dark ones are as https://github.com/folke/tokyonight.nvim gives them, Apache License 2.0 |

Their notices and the licence are in `crates/harlo-core/themes/native/CREDITS`, and Settings → About shows them. Harlo also reads theme files in the Zed editor's theme JSON format from the user's own folder; only the format is shared with that editor, and no code or theme of it is included.

## GStreamer and the libraries it plays videos with (the Mac app)

The Mac app carries the GStreamer libraries and plugins its video player uses, taken from Homebrew's builds and loaded as separate libraries: GStreamer and GLib (LGPL), gettext's libintl (LGPL), and dav1d, libvpx, Opus, libogg, libvorbis, Orc, PCRE2, Graphene, libpng, libjpeg-turbo and the X11 client libraries (BSD, MIT and similar). Each one's licence is in the app, under `Contents/Resources/licenses/video`. Their sources are at the addresses Homebrew's formulae give for these versions.

## Chromium and CEF (the browser panel)

`harlo-browser-helper` runs [Chromium](https://www.chromium.org) through the [Chromium Embedded Framework](https://github.com/chromiumembedded/cef). Neither is part of Harlo's packages: Harlo downloads CEF's official build when the browser panel is turned on, and keeps its `LICENSE.txt` and `CREDITS.html`, with the licences of Chromium and all that's in it, beside it in `~/.local/share/harlo/browser`. CEF's licence:

> Copyright (c) 2008-2020 Marshall A. Greenblatt. Portions Copyright (c)
> 2006-2009 Google Inc. All rights reserved.
>
> Redistribution and use in source and binary forms, with or without
> modification, are permitted provided that the following conditions are
> met:
>
> * Redistributions of source code must retain the above copyright
> notice, this list of conditions and the following disclaimer.
> * Redistributions in binary form must reproduce the above
> copyright notice, this list of conditions and the following disclaimer
> in the documentation and/or other materials provided with the
> distribution.
> * Neither the name of Google Inc. nor the name Chromium Embedded
> Framework nor the names of its contributors may be used to endorse
> or promote products derived from this software without specific prior
> written permission.
>
> THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
> "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
> LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
> A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
> OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
> SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
> LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
> DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
> THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
> (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
> OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

## Potion (local memory search)

`crates/harlo-core/potion/` contains the 8-bit quantized tables of
[MinishLab Potion Base 2M](https://huggingface.co/minishlab/potion-base-2M/tree/389b9f64be5aa4ae7a6bc6fe95ef20ce485ae5da),
MIT, Copyright (c) 2024 Thomas van Dongen. See `crates/harlo-core/potion/LICENSE`.
To reproduce, put `model.safetensors`, `config.json`, `modules.json` and `tokenizer.json`
from that revision in a `potion` folder. Generate into a separate output directory using
`ese_build::Builder::local("potion").license("MIT").quant(ese_build::Quant::U8).generate(out)`
with `ese-build` 0.5.0 on little-endian hardware. Keep the three `.bin` files and rename
`model_constants.rs` to `model_constants.rs.in`. Normal builds use only these local files.
